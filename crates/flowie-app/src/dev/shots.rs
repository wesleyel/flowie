//! Screenshot mode (cargo feature `screenshots`, used by `scripts/screenshots.py`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use flowie_core::{BlockKind, Caret, NodeId, ROOT};
use gpui::{point, px, Context};
use serde_json::Value;

use crate::commands::SettingsTabId;
use crate::pages::node_page::{BlockSel, Target, HEAD};
use crate::pages::PageRoute;
use crate::shell::app_shell::AppShell;

static FRAMES: AtomicU64 = AtomicU64::new(0);
static CALL_FRAME: AtomicU64 = AtomicU64::new(0);
static ANIMATED_AT: AtomicU64 = AtomicU64::new(0);
const QUIET_MS: u64 = 100;

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn drew() {
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

pub fn animating() {
    ANIMATED_AT.store(now_ms(), Ordering::Relaxed);
}

pub fn called() {
    CALL_FRAME.store(FRAMES.load(Ordering::Relaxed), Ordering::Relaxed);
}

fn idle() -> bool {
    FRAMES.load(Ordering::Relaxed) > CALL_FRAME.load(Ordering::Relaxed)
        && now_ms().saturating_sub(ANIMATED_AT.load(Ordering::Relaxed)) >= QUIET_MS
}

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

fn f(p: &Value, k: &str) -> Result<f32, String> {
    p.get(k).and_then(Value::as_f64).map(|v| v as f32).ok_or_else(|| format!("missing `{k}`"))
}

impl AppShell {
    pub fn handle_shot(&mut self, method: &str, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        match method {
            "idle" => Ok(if idle() { "idle" } else { "busy" }.into()),
            "wipe" => {
                self.shot_clear_overlays_and_toasts(cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.navigate(PageRoute::Node(ROOT), None, cx);
                });
                self.session.update(cx, |sess, cx| {
                    for kid in sess.ws.tree.children(ROOT).to_vec() {
                        sess.ws.tree.delete(kid);
                    }
                    for root in sess.ws.tree.trashed() {
                        sess.ws.purge(root);
                    }
                    sess.saved_searches.clear();
                    sess.hide_completed = false;
                    sess.save_searches(cx);
                    sess.set_meta("hide_completed", "0");
                    sess.commit_structure(None, None, None, false, false, cx);
                    sess.ws.history.seal();
                });
                self.sync_cached_page_state(cx);
                Ok("wiped".into())
            }
            "reset" => {
                self.shot_clear_overlays_and_toasts(cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.query.clear();
                        np.refresh_reset(cx);
                        np.edit = None;
                        np.block = None;
                        np.anims.clear();
                        cx.notify();
                    });
                });
                Ok("reset".into())
            }
            "star" => {
                let id = self.agent_node(p, "id", cx)?;
                self.session.update(cx, |sess, cx| sess.set_starred(id, true, "", cx));
                Ok("starred".into())
            }
            "save_search" => {
                let q = s(p, "query").ok_or("missing `query`")?.to_string();
                self.session.update(cx, |sess, cx| {
                    if !sess.saved_searches.contains(&q) {
                        sess.saved_searches.push(q);
                    }
                    sess.save_searches(cx);
                });
                Ok("saved".into())
            }
            "mirror" => {
                let source = self.agent_node(p, "source", cx)?;
                let parent = self.agent_node(p, "parent", cx)?;
                let m = self.session.update(cx, |sess, cx| {
                    let index = sess.ws.tree.children(parent).len();
                    let m = sess.ws.tree.create_mirror(source, parent, index).ok_or("can't mirror into itself")?;
                    sess.commit_structure(None, Some(Caret { node: m, offset: 0 }), None, false, false, cx);
                    sess.ws.history.seal();
                    Ok::<_, String>(m)
                })?;
                Ok(m.to_string())
            }
            "kind" => {
                let id = self.agent_node(p, "id", cx)?;
                let kind = BlockKind::from_name(s(p, "kind").unwrap_or("")).ok_or("unknown kind")?;
                self.session.update(cx, |sess, cx| {
                    sess.ws.tree.set_kind(id, kind);
                    sess.commit_structure(None, Some(Caret { node: id, offset: 0 }), None, false, false, cx);
                    sess.ws.history.seal();
                });
                Ok("kind".into())
            }
            "zoom" => {
                let id = if p.get("id").is_some() { self.agent_node(p, "id", cx)? } else { ROOT };
                self.shot_clear_overlays_and_toasts(cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.navigate(PageRoute::Node(id), None, cx);
                    ph.node_page.update(cx, |np, cx| {
                        np.edit = None;
                        cx.notify();
                    });
                });
                self.sync_cached_page_state(cx);
                Ok("zoomed".into())
            }
            "scroll" => {
                let id = self.agent_node(p, "id", cx)?;
                let ok = self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        let Some(row) = np.display_index(id) else {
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
            "caret" => {
                let id = self.agent_node(p, "id", cx)?;
                let len = {
                    let sess = self.session.read(cx);
                    sess.ws.tree.node(sess.ws.tree.source(id)).text.len()
                };
                let off = p.get("offset").and_then(Value::as_u64).map_or(len, |o| o as usize);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.begin_edit(Target::Text(id), off, false, cx);
                        cx.notify();
                    });
                });
                Ok("caret".into())
            }
            "type" => {
                let text = s(p, "text").ok_or("missing `text`")?;
                self.page_host.update(cx, |ph, cx| {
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
            "palette" => {
                self.shot_clear_overlays_and_toasts(cx);
                let q = s(p, "query").unwrap_or("").to_string();
                self.shot_open_palette_jump(q, cx);
                Ok("palette".into())
            }
            "search" => {
                self.shot_clear_overlays_and_toasts(cx);
                let q = s(p, "query").unwrap_or("").to_string();
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.set_query(q, cx);
                        cx.notify();
                    });
                });
                Ok("search".into())
            }
            "calendar" => {
                self.shot_clear_overlays_and_toasts(cx);
                self.shot_open_calendar(cx);
                Ok("calendar".into())
            }
            "settings" => {
                self.shot_clear_overlays_and_toasts(cx);
                let tab = match s(p, "tab") {
                    Some("appearance") => SettingsTabId::Appearance,
                    Some("agent") => SettingsTabId::Agent,
                    Some("sync") => SettingsTabId::Sync,
                    Some("about") => SettingsTabId::About,
                    Some("general") => SettingsTabId::General,
                    _ => SettingsTabId::Shortcuts,
                };
                self.page_host.update(cx, |ph, cx| {
                    ph.navigate(PageRoute::Settings(tab), None, cx);
                });
                self.sync_cached_page_state(cx);
                Ok("settings".into())
            }
            "sync_start_over" => self.reset_workspace_now(cx).map(|()| "started over".into()),
            "bullet_menu" => {
                let id = self.agent_node(p, "id", cx)?;
                let x = f(p, "x")?;
                let y = f(p, "y")?;
                self.shot_clear_overlays_and_toasts(cx);
                let zoom = self.page_host.read(cx).current_zoom(cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.set_edit_only(None, cx);
                        np.set_block_only(Some(BlockSel { anchor: id, head: id }), cx);
                    });
                });
                self.shot_open_bullet_menu(point(px(x), px(y)), zoom, id, cx);
                Ok("menu".into())
            }
            "package_export" => {
                let id = self.agent_node(p, "id", cx)?;
                let desc = s(p, "description").map(String::from);
                let inc = p.get("include_completed").and_then(Value::as_bool);
                self.shot_clear_overlays_and_toasts(cx);
                self.shot_open_package_export(id, desc, inc, cx);
                Ok("package export".into())
            }
            "package_open" => {
                self.shot_clear_overlays_and_toasts(cx);
                let path = std::path::Path::new(s(p, "path").ok_or("missing `path`")?);
                if self.shot_open_package_file_sync(path, cx) {
                    Ok("dialog".into())
                } else {
                    Ok(self.toast.clone().unwrap_or_default())
                }
            }
            "package_import" => {
                if let Some(import_ent) = self.overlays.read(cx).active_import().cloned() {
                    import_ent.update(cx, |m, cx| m.import_now(cx));
                }
                Ok("imported".into())
            }
            "package_update" => {
                let take: Vec<NodeId> =
                    p.get("take").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str()?.parse().ok()).collect();
                let import_ent = self.overlays.read(cx).active_import().cloned().ok_or("nothing to update")?;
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
                let id = self.agent_node(p, "id", cx)?;
                let key = {
                    let sess = self.session.read(cx);
                    sess.ws.tree.node(sess.ws.tree.source(id)).image.clone()
                };
                self.shot_open_image_preview(key, Some(id), cx);
                Ok("preview".into())
            }
            "package_write" => {
                let path = s(p, "path").ok_or("missing `path`")?;
                let export_ent = self.overlays.read(cx).active_export().cloned().ok_or("no export dialog")?;
                let (title, bytes) = export_ent.read(cx).package_file(cx);
                std::fs::write(path, bytes).map_err(|e| e.to_string())?;
                Ok(title)
            }
            _ => Err(format!("unknown method shot.{method}")),
        }
    }
}

#[cfg(target_os = "macos")]
pub fn apply_appearance() {
    use std::ffi::{c_char, c_void, CStr};
    let name: &CStr = match std::env::var("FLOWIE_SHOT_APPEARANCE").as_deref() {
        Ok("dark") => c"NSAppearanceNameDarkAqua",
        Ok("light") => c"NSAppearanceNameAqua",
        _ => return,
    };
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

#[cfg(not(target_os = "macos"))]
pub fn apply_appearance() {}
