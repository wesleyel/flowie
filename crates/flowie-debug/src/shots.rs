//! Debug & screenshot IPC handlers (`flowie-debug` binary, used by `$FLOWIE_PRIVATE_DIR/scripts/macos.py` and `flowie-debug shot`).

use std::path::PathBuf;

use flowie_core::{markup, BlockKind, Caret, NodeId, ROOT};
use gpui::{point, px, Context, SharedString};
use serde_json::{json, Value};

use flowie_app::outline::node_page::popover::PopoverKind;
use flowie_app::outline::node_page::{BlockSel, Target, HEAD};
use flowie_app::page::PageRoute;
use flowie_app::shell::app_shell::AppShell;
use flowie_ui::command_schema::{BindingTarget, CommandId, SettingsTabId};
use flowie_ui::config::{ContentWidth, LineSpacing, ThemeMode};
use flowie_ui::text::rich;
use flowie_ui::ui::probe::idle;

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

fn f(p: &Value, k: &str) -> Result<f32, String> {
    p.get(k).and_then(Value::as_f64).map(|v| v as f32).ok_or_else(|| format!("missing `{k}`"))
}

/// A parameter that may be absent, but must be a number when present.
fn opt_f64(p: &Value, k: &str) -> Result<Option<f64>, String> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().map(Some).ok_or_else(|| format!("`{k}` must be a number")),
    }
}

fn resolve_trashed_id(trashed: &[NodeId], raw: &str) -> Result<NodeId, String> {
    let trimmed = raw.trim().trim_start_matches("id:");
    if let Ok(full) = trimmed.parse::<NodeId>() {
        if trashed.contains(&full) {
            return Ok(full);
        }
        return Err(format!("no trashed bullet with id {trimmed}"));
    }
    let hex: String = trimmed.chars().filter(|c| *c != '-').collect::<String>().to_ascii_lowercase();
    if hex.is_empty() || hex.len() > 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid trashed bullet id `{raw}`"));
    }
    let matches: Vec<NodeId> = trashed.iter().copied().filter(|id| id.to_string().starts_with(&hex)).collect();
    match matches.as_slice() {
        [] => Err(format!("no trashed bullet with id {trimmed}")),
        [one] => Ok(*one),
        many => {
            let list: Vec<String> = many.iter().take(5).map(ToString::to_string).collect();
            Err(format!("trashed bullet id {trimmed} is ambiguous; it could be {}", list.join(", ")))
        }
    }
}

/// A `shot.*` request (without its prefix) on the shell: set the window up for a screenshot.
pub fn handle_shot(shell: &mut AppShell, method: &str, p: &Value, cx: &mut Context<AppShell>) -> Result<String, String> {
    match method {
        "idle" => Ok(if idle() { "idle" } else { "busy" }.into()),
        "state" => {
            let sess = shell.session.read(cx);
            let cfg = shell.config.read(cx).config();
            let ph = shell.page_host.read(cx);
            let np = ph.node_page.read(cx);
            let route = match ph.active_route(cx) {
                PageRoute::Node(_) => "node".to_string(),
                PageRoute::Trash => "trash".to_string(),
                PageRoute::WhatsNew => "whats_new".to_string(),
                PageRoute::Settings(tab) => format!("settings:{}", tab.as_str()),
            };
            let zoom = if np.model.zoom == ROOT { "home".to_string() } else { np.model.zoom.to_string() };
            Ok(json!({
                "nodes": sess.ws.tree.len(),
                "roots": sess.ws.tree.children(ROOT).len(),
                "saved_searches": sess.saved_searches.len(),
                "templates": sess.templates.len(),
                "hide_completed": sess.hide_completed,
                "route": route,
                "zoom": zoom,
                "display_rows": np.model.display.len(),
                "query": np.model.query,
                "sidebar_open": cfg.sidebar_open,
                "sidebar_width": cfg.sidebar_width,
                "reading_mode": np.reading_mode,
                "toast": shell.toast,
            })
            .to_string())
        }
        "shortcuts" => {
            let cfg = shell.config.read(cx).config();
            let list: Vec<Value> = flowie_app::actions::keymap::rows()
                .into_iter()
                .filter_map(|spec| {
                    let id = spec.shortcut_id?;
                    let keys = flowie_app::actions::keymap::keys_for(id, cfg);
                    let display: Vec<String> = keys.iter().map(|k| flowie_ui::platform::key_text(k)).collect();
                    Some(json!({
                        "id": id,
                        "group": spec.group.id(),
                        "label": spec.label(),
                        "target": (spec.target)(),
                        "keys": keys,
                        "display": display,
                    }))
                })
                .collect();
            serde_json::to_string(&list).map_err(|e| e.to_string())
        }
        "wipe" => {
            shell.shot_clear_overlays_and_toasts(cx);
            shell.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    c.sidebar_open = false;
                    c.sidebar_width = 0;
                });
            });
            shell.page_host.update(cx, |ph, cx| {
                ph.sidebar.clear_expanded();
                ph.node_page.update(cx, |np, _| np.model.search_expanded.clear());
                ph.navigate(PageRoute::Node(ROOT), None, cx);
            });
            shell.session.update(cx, |sess, cx| {
                for kid in sess.ws.tree.children(ROOT).to_vec() {
                    sess.ws.tree.delete(kid);
                }
                for root in sess.ws.tree.trashed() {
                    sess.ws.purge(root);
                }
                sess.saved_searches.clear();
                sess.templates.clear();
                sess.hide_completed = false;
                sess.save_searches(cx);
                sess.save_templates_raw();
                sess.set_meta("hide_completed", "0");
                sess.commit_structure(None, None, None, false, false, cx);
                sess.ws.history.seal();
            });
            shell.sync_cached_page_state(cx);
            Ok("wiped".into())
        }
        "reset" => {
            shell.shot_clear_overlays_and_toasts(cx);
            shell.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    c.sidebar_open = false;
                });
            });
            shell.page_host.update(cx, |ph, cx| {
                ph.sidebar.clear_expanded();
                ph.node_page.update(cx, |np, cx| {
                    np.model.query.clear();
                    np.model.search_expanded.clear();
                    np.refresh_reset(cx);
                    np.edit = None;
                    np.model.block = None;
                    np.anims.clear();
                    cx.notify();
                });
            });
            Ok("reset".into())
        }
        "sidebar" => {
            let open = p.get("open").and_then(Value::as_bool).unwrap_or(true);
            let width = p.get("width").and_then(Value::as_u64).map(|w| w as u16);
            let mut expand_ids = Vec::new();
            if let Some(arr) = p.get("expand").and_then(Value::as_array) {
                for v in arr {
                    if let Some(raw) = v.as_str() {
                        let param = json!({ "id": raw });
                        expand_ids.push(shell.agent_node(&param, "id", cx)?);
                    }
                }
            }
            shell.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    c.sidebar_open = open;
                    if let Some(w) = width {
                        c.sidebar_width = w;
                    }
                });
            });
            shell.page_host.update(cx, |ph, cx| {
                let tree = &shell.session.read(cx).ws.tree;
                for id in expand_ids {
                    ph.sidebar.reveal_ancestors(tree, id);
                    if !ph.sidebar.is_expanded(id) {
                        ph.sidebar.toggle_expanded(id);
                    }
                }
                cx.notify();
            });
            cx.refresh_windows();
            Ok("sidebar".into())
        }
        "template" => {
            let id = shell.agent_node(p, "id", cx)?;
            let name = s(p, "name").unwrap_or("");
            let abbr = s(p, "abbr").unwrap_or("");
            shell.session.update(cx, |sess, cx| {
                sess.set_template_meta(id, name, abbr, cx);
            });
            Ok("template".into())
        }
        "search_expand" => {
            let id = shell.agent_node(p, "id", cx)?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    if np.model.search_expanded.insert(id) {
                        np.refresh(true, cx);
                        cx.notify();
                    }
                });
            });
            Ok("search_expanded".into())
        }
        "star" => {
            let id = shell.agent_node(p, "id", cx)?;
            shell.session.update(cx, |sess, cx| sess.set_starred(id, true, "", cx));
            Ok("starred".into())
        }
        "save_search" => {
            let q = s(p, "query").ok_or("missing `query`")?.to_string();
            shell.session.update(cx, |sess, cx| {
                if !sess.saved_searches.contains(&q) {
                    sess.saved_searches.push(q);
                }
                sess.save_searches(cx);
            });
            Ok("saved".into())
        }
        "mirror" => {
            let source = shell.agent_node(p, "source", cx)?;
            let parent = shell.agent_node(p, "parent", cx)?;
            let m = shell.session.update(cx, |sess, cx| {
                let index = sess.ws.tree.children(parent).len();
                let m = sess.ws.tree.create_mirror(source, parent, index).ok_or("can't mirror into itself")?;
                sess.commit_structure(None, Some(Caret::text(m, 0)), None, false, false, cx);
                sess.ws.history.seal();
                Ok::<_, String>(m)
            })?;
            Ok(m.to_string())
        }
        "kind" => {
            let id = shell.agent_node(p, "id", cx)?;
            let kind = BlockKind::from_name(s(p, "kind").unwrap_or("")).ok_or("unknown kind")?;
            shell.session.update(cx, |sess, cx| {
                sess.ws.tree.set_kind(id, kind);
                sess.commit_structure(None, Some(Caret::text(id, 0)), None, false, false, cx);
                sess.ws.history.seal();
            });
            Ok("kind".into())
        }
        "zoom" => {
            let id = if p.get("id").is_some() { shell.agent_node(p, "id", cx)? } else { ROOT };
            shell.shot_clear_overlays_and_toasts(cx);
            shell.page_host.update(cx, |ph, cx| {
                ph.navigate(PageRoute::Node(id), None, cx);
                ph.node_page.update(cx, |np, cx| {
                    np.edit = None;
                    cx.notify();
                });
            });
            shell.sync_cached_page_state(cx);
            Ok("zoomed".into())
        }
        "scroll" => {
            if p.get("px").is_some() || p.get("ratio").is_some() {
                let top_px = opt_f64(p, "px")?;
                let ratio = opt_f64(p, "ratio")?;
                let drag = p.get("drag").and_then(Value::as_bool);
                shell.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| match (top_px, ratio) {
                        (Some(top), _) => np.scroll_to_px(top, drag, cx),
                        (_, Some(r)) => np.scroll_to_ratio(r, drag, cx),
                        _ => np.scroll_to_px(0.0, drag, cx),
                    });
                });
                return Ok("scrolled".into());
            }
            let id = shell.agent_node(p, "id", cx)?;
            let ok = shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    let Some(row) = np.model.display_index(id) else {
                        return false;
                    };
                    np.list.scroll_to(gpui::ListOffset { item_ix: row + HEAD, offset_in_item: px(0.) });
                    cx.notify();
                    true
                })
            });
            if !ok {
                return Err("that bullet isn't on this page".into());
            }
            Ok("scrolled".into())
        }
        "sidebar_scroll" => {
            if !shell.config.read(cx).config().sidebar_open {
                return Err("the sidebar is closed".into());
            }
            let ratio = f(p, "ratio")?.clamp(0.0, 1.0);
            shell.page_host.update(cx, |ph, cx| {
                let handle = ph.sidebar.scroll_handle().0.borrow().base_handle.clone();
                let max_y = f32::from(handle.max_offset().y).max(0.0);
                handle.set_offset(point(handle.offset().x, px(-(max_y * ratio))));
                cx.notify();
            });
            Ok("sidebar_scrolled".into())
        }
        "inline_query" => {
            let id = shell.agent_node(p, "id", cx)?;
            let req_page = p.get("page").and_then(Value::as_u64).map(|n| n as usize);
            let expr = {
                let sess = shell.session.read(cx);
                // Code blocks never render query results, so pages set for them would be invisible.
                if sess.ws.tree.kind(id) == BlockKind::Code {
                    return Err("code blocks do not show inline queries".into());
                }
                let src = sess.ws.tree.node(sess.ws.tree.source(id));
                markup::parse_inline_query(&src.text).ok_or("bullet is not an inline query")?.to_string()
            };
            let eval = |shell: &AppShell, cx: &gpui::App| shell.page_host.read(cx).node_page.read(cx).eval_inline_query_page(id, &expr, cx);
            let mut view = eval(shell, cx);
            if let Some(page) = req_page {
                // Store only a page that exists, like the footer's own buttons do.
                let page = page.min(view.page_count - 1);
                shell.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.set_inline_query_page(id, page, cx);
                    });
                });
                view = eval(shell, cx);
            }
            Ok(json!({ "page": view.page, "page_count": view.page_count, "total": view.all.len() }).to_string())
        }
        "caret" => {
            let id = shell.agent_node(p, "id", cx)?;
            let note = p.get("note").and_then(Value::as_bool).unwrap_or(false);
            let len = {
                let sess = shell.session.read(cx);
                let n = sess.ws.tree.node(sess.ws.tree.source(id));
                if note {
                    n.note.len()
                } else {
                    n.text.len()
                }
            };
            let off = p.get("offset").and_then(Value::as_u64).map_or(len, |o| (o as usize).min(len));
            let end = p.get("end").and_then(Value::as_u64).map(|e| (e as usize).min(len));
            let target = if note { Target::Note(id) } else { Target::Text(id) };
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.begin_edit(target, off, false, cx);
                    if let (Some(end), Some(edit)) = (end, np.edit.as_mut()) {
                        edit.sel = off.min(end)..off.max(end);
                    }
                    cx.notify();
                });
            });
            Ok("caret".into())
        }
        "capsule" => {
            let open = p.get("open").and_then(Value::as_bool).unwrap_or(false);
            let close = p.get("close").and_then(Value::as_bool).unwrap_or(false);
            let confirm = p.get("confirm").and_then(Value::as_bool).unwrap_or(false);
            let open_after = p.get("open_after").and_then(Value::as_bool).unwrap_or(false);
            let text = match p.get("text") {
                None => None,
                Some(v) => Some(v.as_str().ok_or("`text` must be a string")?),
            };
            let field = match p.get("field") {
                None => 0,
                Some(_) if text.is_none() => return Err("`field` requires `text`".into()),
                Some(v) => v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or("`field` must be a non-negative integer")?,
            };
            if close && (open || text.is_some() || confirm) {
                return Err("`close` cannot be combined with opening, editing or confirming a capsule".into());
            }
            if open_after && !confirm {
                return Err("`open_after` requires `confirm`".into());
            }
            if !open && !close && text.is_none() && !confirm {
                return Err("expected `open`, `text`, `confirm` or `close`".into());
            }

            let handle = shell.window_handle.ok_or("no live window")?;
            let page = shell.page_host.read(cx).active_node_page(cx).ok_or("the window is not showing an outline page")?;
            handle
                .update(cx, |_, window, cx| {
                    page.update(cx, |np, cx| {
                        if close {
                            if !np.close_capsule_overlays(window, cx) {
                                return Err("no active capsule panel".into());
                            }
                            return Ok("closed".into());
                        }
                        if open {
                            let cap = np.capsule_at_caret(cx).ok_or("no capsule at caret")?;
                            let fallback = np.edit.as_ref().and_then(|e| e.bounds.map(|b| b.origin)).unwrap_or_default();
                            np.open_capsule_panel(cap, fallback, window, cx);
                        }
                        if let Some(text) = text {
                            np.set_capsule_field_text(field, text, window, cx)?;
                        }
                        if confirm {
                            np.try_commit_capsule_panel(open_after, window, cx)?;
                            return Ok("confirmed".into());
                        }
                        Ok("capsule".into())
                    })
                })
                .map_err(|e| format!("window update failed: {e}"))?
        }
        "block_select" => {
            let anchor = shell.agent_node(p, "anchor", cx)?;
            let head = if p.get("head").is_some() { shell.agent_node(p, "head", cx)? } else { anchor };
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.set_edit_only(None, cx);
                    np.set_block_only(Some(BlockSel { anchor, head }), cx);
                    cx.notify();
                });
            });
            Ok("selected".into())
        }
        "paste_text" => {
            let text = s(p, "text").ok_or("missing `text`")?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    let sel = np.edit.as_ref().map_or(0..0, |e| e.sel.clone());
                    np.replace_edit_text(sel, text, false, cx);
                    np.session.update(cx, |sess, _| sess.ws.history.seal());
                });
            });
            Ok("pasted".into())
        }
        "insert_image" => {
            let path = PathBuf::from(s(p, "path").ok_or("missing `path`")?);
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.insert_image_files(&[path], None, cx);
                });
            });
            Ok("inserted".into())
        }
        "cmd" => {
            let id = s(p, "id").ok_or("missing `id`")?;
            let args = p.get("args").cloned().unwrap_or(Value::Null);
            shell.shot_dispatch(BindingTarget::Command { id: CommandId::new(id), args }, cx);
            Ok("dispatched".into())
        }
        "format_menu" => {
            let x = f(p, "x")?;
            let y = f(p, "y")?;
            let sel = shell.page_host.read(cx).node_page.read(cx).edit.as_ref().map_or(0..0, |e| e.sel.clone());
            shell.shot_open_format_menu(point(px(x), px(y)), sel, cx);
            Ok("format_menu".into())
        }
        "hover_link" => {
            let close = p.get("close").and_then(Value::as_bool).unwrap_or(false);
            if close {
                shell.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.popover.close();
                        cx.notify();
                    });
                });
                return Ok("closed".into());
            }
            let target = shell.agent_node(p, "target", cx)?;
            let x = f(p, "x")?;
            let y = f(p, "y")?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.popover.shot_open(PopoverKind::Link(target), point(px(x), px(y)));
                    cx.notify();
                });
            });
            Ok("hovered".into())
        }
        "math_error" => {
            let id = shell.agent_node(p, "id", cx)?;
            let x = f(p, "x")?;
            let y = f(p, "y")?;
            let note = p.get("note").and_then(Value::as_bool).unwrap_or(false);
            let raw = {
                let sess = shell.session.read(cx);
                let node = sess.ws.tree.node(sess.ws.tree.source(id));
                if note {
                    node.note.clone()
                } else {
                    node.text.clone()
                }
            };
            let parsed = markup::parse_markup(&raw);
            let mut found: Option<PopoverKind> = None;
            for span in &parsed.spans {
                if let markup::SpanKind::Math { source, display } = span.kind.clone() {
                    let math_src = &raw[source];
                    match rich::layout_math_tolerant(math_src, display) {
                        Ok(tol) if !tol.diagnostics.is_empty() => {
                            found = Some(PopoverKind::MathError {
                                anchor_node: Some(id),
                                source: SharedString::from(math_src.to_string()),
                                display,
                                diagnostics: tol.diagnostics,
                                hard_error: None,
                            });
                            break;
                        }
                        Err(err) => {
                            found = Some(PopoverKind::MathError {
                                anchor_node: Some(id),
                                source: SharedString::from(math_src.to_string()),
                                display,
                                diagnostics: std::sync::Arc::from([]),
                                hard_error: Some(SharedString::from(err)),
                            });
                            break;
                        }
                        _ => {}
                    }
                }
            }
            let kind = found.ok_or("no math diagnostics on that bullet")?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.popover.shot_open(kind, point(px(x), px(y)));
                    cx.notify();
                });
            });
            Ok("math_error".into())
        }
        "wheel" => {
            let dy = f(p, "dy")?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.wheel.push(px(dy));
                    cx.notify();
                });
            });
            Ok("wheeled".into())
        }
        "palette_update" => {
            let query = s(p, "query").map(str::to_string);
            let delta = p.get("delta").and_then(Value::as_i64).map(|d| d as isize);
            let confirm = p.get("confirm").and_then(Value::as_bool).unwrap_or(false);
            if let Some(pal) = shell.overlays.read(cx).active_palette().cloned() {
                pal.update(cx, |m, cx| {
                    if let Some(q) = query {
                        m.set_query(q, cx);
                    }
                    if let Some(d) = delta {
                        m.move_selection(d, cx);
                    }
                    if confirm {
                        m.confirm(cx);
                    }
                });
            }
            Ok("palette_updated".into())
        }
        "calendar_open_day" => {
            let date = s(p, "date").ok_or("missing `date`")?.to_string();
            shell.shot_clear_overlays_and_toasts(cx);
            shell.shot_calendar_open_day(date, cx);
            Ok("calendar_day".into())
        }
        "trash_restore" => {
            let id = match p.get("id").filter(|v| !v.is_null()) {
                Some(v) => {
                    let raw = v.as_str().ok_or("`id` must be a string")?;
                    let trashed = shell.session.read(cx).ws.tree.trashed();
                    Some(resolve_trashed_id(&trashed, raw)?)
                }
                None => None,
            };
            let restored = shell.page_host.update(cx, |ph, cx| ph.shot_restore_trash(id, cx))?;
            Ok(restored.to_string())
        }
        "row_bounds" => {
            let id = shell.agent_node(p, "id", cx)?;
            let info = shell.page_host.read(cx).node_page.read(cx);
            let Some(row) = info.model.display_index(id) else {
                return Err("bullet not visible on this page".into());
            };
            let depth = info.model.display.get(row).map_or(0, |r| r.row.depth);
            let Some(b) = info.list.bounds_for_item(row + HEAD) else {
                return Err("bullet row not laid out yet".into());
            };
            Ok(json!({
                "x": f32::from(b.origin.x),
                "y": f32::from(b.origin.y),
                "w": f32::from(b.size.width),
                "h": f32::from(b.size.height),
                "depth": depth,
            })
            .to_string())
        }
        "toast" => {
            shell.shot_clear_toast(cx);
            if let Some(text) = s(p, "text").map(str::trim).filter(|t| !t.is_empty()) {
                shell.toast = Some(text.to_string());
                cx.notify();
                return Ok("toast".into());
            }
            Ok("cleared".into())
        }
        "clear_toast" => {
            shell.shot_clear_toast(cx);
            Ok("cleared".into())
        }
        "type" => {
            let text = s(p, "text").ok_or("missing `text`")?;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    for ch in text.chars() {
                        let at = np.edit.as_ref().map_or(0, |e| e.caret());
                        np.replace_edit_text(at..at, &ch.to_string(), false, cx);
                    }
                    np.session.update(cx, |sess, _| sess.ws.history.seal());
                });
            });
            Ok("typed".into())
        }
        "inline_move" => {
            let delta = p.get("delta").and_then(Value::as_i64).unwrap_or(1) as isize;
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.inline_move(delta, cx);
                });
            });
            Ok("moved".into())
        }
        "inline_confirm" => {
            shell.shot_inline_confirm(cx);
            Ok("confirmed".into())
        }
        "fold" => {
            let id = shell.agent_node(p, "id", cx)?;
            let collapsed = p.get("collapsed").and_then(Value::as_bool).unwrap_or(true);
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.set_edit_only(Some(flowie_app::outline::node_page::Edit::new(Target::Text(id), 0)), cx);
                    np.set_fold(collapsed, cx);
                });
            });
            Ok("folded".into())
        }
        "theme" => {
            let mode = match s(p, "mode") {
                Some("light") => Some(ThemeMode::Light),
                Some("dark") => Some(ThemeMode::Dark),
                Some("system") => Some(ThemeMode::System),
                _ => None,
            };
            let accent = s(p, "accent").map(str::to_string);
            let light_theme = s(p, "light_theme").map(str::to_string);
            let dark_theme = s(p, "dark_theme").map(str::to_string);
            let content_width = match s(p, "content_width") {
                Some("narrow") => Some(ContentWidth::Narrow),
                Some("medium") => Some(ContentWidth::Medium),
                Some("full") => Some(ContentWidth::Full),
                _ => None,
            };
            let line_spacing = match s(p, "line_spacing") {
                Some("normal") => Some(LineSpacing::Normal),
                Some("wide") => Some(LineSpacing::Wide),
                Some("relaxed") => Some(LineSpacing::Relaxed),
                _ => None,
            };
            let agent_follow = p.get("agent_follow_edits").and_then(Value::as_bool);
            if let Some(m) = mode {
                if let Some(dark) = m.forced_dark() {
                    set_mac_appearance(dark);
                }
            }
            shell.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    if let Some(m) = mode {
                        c.theme = m;
                    }
                    if let Some(a) = accent {
                        c.accent = a;
                    }
                    if let Some(lt) = light_theme {
                        c.light_theme = lt;
                    }
                    if let Some(dt) = dark_theme {
                        c.dark_theme = dt;
                    }
                    if let Some(cw) = content_width {
                        c.content_width = cw;
                    }
                    if let Some(ls) = line_spacing {
                        c.line_spacing = ls;
                    }
                    if let Some(af) = agent_follow {
                        c.agent_follow_edits = af;
                    }
                });
            });
            cx.refresh_windows();
            Ok("themed".into())
        }
        "palette" => {
            shell.shot_clear_overlays_and_toasts(cx);
            let q = s(p, "query").unwrap_or("").to_string();
            shell.shot_open_palette_jump(q, cx);
            Ok("palette".into())
        }
        "search" => {
            shell.shot_clear_overlays_and_toasts(cx);
            let q = s(p, "query").unwrap_or("").to_string();
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.set_query(q, cx);
                    cx.notify();
                });
            });
            Ok("search".into())
        }
        "calendar" => {
            shell.shot_clear_overlays_and_toasts(cx);
            shell.shot_open_calendar(cx);
            Ok("calendar".into())
        }
        "settings" => {
            shell.shot_clear_overlays_and_toasts(cx);
            let tab = match s(p, "tab") {
                Some("appearance") => SettingsTabId::Appearance,
                Some("agent") => SettingsTabId::Agent,
                Some("sync") => SettingsTabId::Sync,
                Some("about") => SettingsTabId::About,
                Some("general") => SettingsTabId::General,
                Some("editor") => SettingsTabId::Editor,
                _ => SettingsTabId::Shortcuts,
            };
            let open: Option<&'static str> = s(p, "open").map(|id| &*Box::leak(id.to_string().into_boxed_str()));
            shell.page_host.update(cx, |ph, cx| {
                ph.navigate(PageRoute::Settings(tab), None, cx);
                if let Some(id) = open {
                    ph.shot_open_settings_select(id, cx);
                }
            });
            shell.sync_cached_page_state(cx);
            Ok("settings".into())
        }
        "sync_start_over" => shell.reset_workspace_now(cx).map(|()| "started over".into()),
        "bullet_menu" => {
            let id = shell.agent_node(p, "id", cx)?;
            let x = f(p, "x")?;
            let y = f(p, "y")?;
            shell.shot_clear_overlays_and_toasts(cx);
            let zoom = shell.page_host.read(cx).current_zoom(cx);
            shell.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    np.set_edit_only(None, cx);
                    np.set_block_only(Some(BlockSel { anchor: id, head: id }), cx);
                });
            });
            shell.shot_open_bullet_menu(point(px(x), px(y)), zoom, id, cx);
            Ok("menu".into())
        }
        "package_export" => {
            let id = shell.agent_node(p, "id", cx)?;
            let desc = s(p, "description").map(String::from);
            let inc = p.get("include_completed").and_then(Value::as_bool);
            shell.shot_clear_overlays_and_toasts(cx);
            shell.shot_open_package_export(id, desc, inc, cx);
            Ok("package export".into())
        }
        "package_open" => {
            shell.shot_clear_overlays_and_toasts(cx);
            let path = std::path::Path::new(s(p, "path").ok_or("missing `path`")?);
            if shell.shot_open_package_file_sync(path, cx) {
                Ok("dialog".into())
            } else {
                Ok(shell.toast.clone().unwrap_or_default())
            }
        }
        "package_import" => {
            if let Some(import_ent) = shell.overlays.read(cx).active_import().cloned() {
                import_ent.update(cx, |m, cx| m.import_now(cx));
            }
            Ok("imported".into())
        }
        "package_update" => {
            let take: Vec<NodeId> =
                p.get("take").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str()?.parse().ok()).collect();
            let import_ent = shell.overlays.read(cx).active_import().cloned().ok_or("nothing to update")?;
            let summary = import_ent.update(cx, |m, cx| {
                let (plan, take_theirs) = m.update_mut().ok_or("nothing to update")?;
                take_theirs.extend(take);
                let summary = format!("{plan:?}");
                m.update_now(cx);
                Ok::<_, String>(summary)
            })?;
            Ok(summary)
        }
        "image_preview" => {
            let id = shell.agent_node(p, "id", cx)?;
            let key = {
                let sess = shell.session.read(cx);
                sess.ws.tree.node(sess.ws.tree.source(id)).image.clone()
            };
            shell.shot_open_image_preview(key, Some(id), cx);
            Ok("preview".into())
        }
        "package_write" => {
            let path = s(p, "path").ok_or("missing `path`")?;
            let export_ent = shell.overlays.read(cx).active_export().cloned().ok_or("no export dialog")?;
            let (title, bytes) = export_ent.read(cx).package_file(cx);
            std::fs::write(path, bytes).map_err(|e| e.to_string())?;
            Ok(title)
        }
        _ => Err(format!("unknown method shot.{method}")),
    }
}

static HEADLESS_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn mark_headless() {
    HEADLESS_ACTIVE.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_headless() -> bool {
    HEADLESS_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "macos")]
pub fn set_mac_appearance(dark: bool) {
    if HEADLESS_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    use std::ffi::{c_char, c_void, CStr};
    let name: &CStr = if dark { c"NSAppearanceNameDarkAqua" } else { c"NSAppearanceNameAqua" };
    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    type Send0 = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type Send1 = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) -> *mut c_void;
    unsafe {
        let send0: Send0 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let send1: Send1 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let app = send0(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
        let string = send1(objc_getClass(c"NSString".as_ptr()), sel_registerName(c"stringWithUTF8String:".as_ptr()), name.as_ptr().cast());
        let appearance = send1(objc_getClass(c"NSAppearance".as_ptr()), sel_registerName(c"appearanceNamed:".as_ptr()), string);
        send1(app, sel_registerName(c"setAppearance:".as_ptr()), appearance);
    }
}

#[cfg(target_os = "macos")]
pub fn apply_appearance() {
    match std::env::var("FLOWIE_SHOT_APPEARANCE").as_deref() {
        Ok("dark") => set_mac_appearance(true),
        Ok("light") => set_mac_appearance(false),
        _ => {}
    }
}

#[cfg(not(target_os = "macos"))]
fn set_mac_appearance(_dark: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn apply_appearance() {}

#[cfg(test)]
mod tests {
    use super::*;

    const A: NodeId = NodeId(0x3f9a1c00_0000_4000_8000_000000000001);
    const B: NodeId = NodeId(0x3f9a1c70_0000_4000_8000_000000000002);
    const C: NodeId = NodeId(0xb70e4200_0000_4000_8000_000000000003);

    #[test]
    fn resolve_trashed_id_matches_full_uuid_and_unique_prefix() {
        let trashed = [A, B, C];
        assert_eq!(resolve_trashed_id(&trashed, &A.to_string()), Ok(A));
        assert_eq!(resolve_trashed_id(&trashed, "3f9a1c00-0000-4000-8000-000000000001"), Ok(A));
        assert_eq!(resolve_trashed_id(&trashed, "id:b70e42"), Ok(C));
        assert_eq!(resolve_trashed_id(&trashed, "B70E"), Ok(C));
        assert_eq!(resolve_trashed_id(&trashed, "3f9a1c7"), Ok(B));
    }

    #[test]
    fn resolve_trashed_id_reports_missing_ambiguous_and_invalid() {
        let trashed = [A, B, C];
        let err_missing = resolve_trashed_id(&trashed, "deadbeef").unwrap_err();
        assert!(err_missing.contains("no trashed bullet"), "{err_missing}");

        let err_full_missing = resolve_trashed_id(&trashed, "00000000000000000000000000000099").unwrap_err();
        assert!(err_full_missing.contains("no trashed bullet"), "{err_full_missing}");

        let err_ambig = resolve_trashed_id(&trashed, "3f9a1c").unwrap_err();
        assert!(err_ambig.contains("ambiguous"), "{err_ambig}");

        let err_invalid = resolve_trashed_id(&trashed, "not-hex!").unwrap_err();
        assert!(err_invalid.contains("invalid"), "{err_invalid}");
    }
}
