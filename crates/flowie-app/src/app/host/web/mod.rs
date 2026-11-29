//! Flowie in the browser: GPUI Canvas rendering (`gpui_web`), SQLite `memvfs` backed by OPFS
//! via `storage-worker.ts`, `FetchHttpClient` sync, `localStorage` config, and browser
//! clipboard / file / drop bridges.

pub mod clipboard;
pub mod files;
pub mod images;
pub mod opfs;
pub mod stars;
pub mod storage;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use flowie_core::images::ImageDir;
use flowie_core::{BlockKind, NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{App, AsyncApp, WeakEntity, WindowOptions};
use gpui_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use http_client::HttpClient;
use serde::Serialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{i18n, platform};
use crate::image::is_image_path;
use crate::outline::{Outline, Target};
use crate::{share, ui, Assets};

const WEB_FONTS: &[&[u8]] = &[
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-Regular.otf"),
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-Medium.otf"),
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-SemiBold.otf"),
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-Bold.otf"),
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-Italic.otf"),
    include_bytes!("../../../../assets/web-fonts/IBMPlexSans-BoldItalic.otf"),
    include_bytes!("../../../../assets/web-fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../../../../assets/web-fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../../../../assets/web-fonts/FlowieSymbols.ttf"),
];

fn load_web_fonts(cx: &App) {
    let fonts = WEB_FONTS.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        opfs::web_error(&format!("flowie: failed to load bundled web fonts: {err}"));
    }
}

fn zoom_from_location_hash() -> Option<NodeId> {
    let hash = web_sys::window()?.location().hash().ok()?;
    let raw = hash.strip_prefix('#').unwrap_or(&hash).trim();
    if raw.is_empty() {
        return Some(ROOT);
    }
    raw.parse::<NodeId>().ok()
}

fn attach_browser_listeners(outline: WeakEntity<Outline>, cx: AsyncApp) {
    let Some(window) = web_sys::window() else { return };
    let Some(doc) = window.document() else { return };

    // External drag & drop of images / packages / documents onto the canvas.
    let dragover = Closure::<dyn FnMut(web_sys::DragEvent)>::new(|ev: web_sys::DragEvent| {
        if ev.data_transfer().is_some_and(|dt| dt.types().includes(&"Files".into(), 0)) {
            ev.prevent_default();
        }
    });
    let outline_drop = outline.clone();
    let cx_drop = cx.clone();
    let drop = Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |ev: web_sys::DragEvent| {
        let Some(files) = ev.data_transfer().and_then(|dt| dt.files()) else { return };
        if files.length() == 0 {
            return;
        }
        ev.prevent_default();
        let mut list = Vec::with_capacity(files.length() as usize);
        for i in 0..files.length() {
            if let Some(f) = files.item(i) {
                list.push(f);
            }
        }
        let outline_inner = outline_drop.clone();
        let mut cx_inner = cx_drop.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut items = Vec::with_capacity(list.len());
            for f in list {
                if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await {
                    items.push((f.name(), js_sys::Uint8Array::new(&buf).to_vec()));
                }
            }
            if items.is_empty() {
                return;
            }
            let _ = outline_inner.update(&mut cx_inner, |o, cx| {
                if items.iter().all(|(n, _)| is_image_path(Path::new(n))) {
                    let bytes: Vec<Vec<u8>> = items.into_iter().map(|(_, b)| b).collect();
                    o.insert_images(bytes, None, cx);
                } else if items.len() == 1 && share::is_package(Path::new(&items[0].0)) {
                    let (name, bytes) = &items[0];
                    o.open_package_bytes(bytes, name, cx);
                } else {
                    let docs: Vec<Vec<flowie_core::Item>> =
                        items.into_iter().filter_map(|(_, b)| String::from_utf8(b).ok()).map(|s| flowie_core::io::parse_any(&s)).collect();
                    let count: usize = docs.iter().map(|d| flowie_core::Item::count(d)).sum();
                    if count > 0 {
                        let (parent, index) = match o.editing_node().filter(|id| *id != o.zoom) {
                            Some(id) => (o.ws.tree.parent(id), o.ws.tree.index_in_parent(id) + 1),
                            None => (o.zoom, o.ws.tree.children(o.zoom).len()),
                        };
                        let mut top = Vec::new();
                        for d in docs {
                            top.extend(o.ws.tree.insert_items(parent, index + top.len(), &d));
                        }
                        o.commit_structure(None, cx);
                    }
                }
            });
        });
    });

    // Hash deep links (#<node-id>).
    let outline_hash = outline.clone();
    let mut cx_hash = cx.clone();
    let hashchange = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if let Some(id) = zoom_from_location_hash() {
            let _ = outline_hash.update(&mut cx_hash, |o, cx| {
                o.zoom_to(id, cx);
            });
        }
    });

    // Flush SQLite + OPFS before tab hide or unload.
    let outline_hide = outline.clone();
    let mut cx_hide = cx.clone();
    let pagehide = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        let _ = outline_hide.update(&mut cx_hide, |o, _| {
            let _ = o.flush();
        });
        opfs::flush_db_to_opfs();
    });

    let outline_vis = outline.clone();
    let mut cx_vis = cx.clone();
    let doc_vis = doc.clone();
    let vischange = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if doc_vis.hidden() {
            let _ = outline_vis.update(&mut cx_vis, |o, _| {
                let _ = o.flush();
            });
            opfs::flush_db_to_opfs();
        }
    });

    let _ = doc.add_event_listener_with_callback("dragover", dragover.as_ref().unchecked_ref());
    let _ = doc.add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("hashchange", hashchange.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("pagehide", pagehide.as_ref().unchecked_ref());
    let _ = doc.add_event_listener_with_callback("visibilitychange", vischange.as_ref().unchecked_ref());

    dragover.forget();
    drop.forget();
    hashchange.forget();
    pagehide.forget();
    vischange.forget();

    // Read-only inspector for Playwright E2E tests (no runtime cost until invoked).
    let inspect = Closure::<dyn Fn() -> String>::new(move || {
        #[derive(Serialize)]
        struct InspectRow {
            id: String,
            text: String,
            depth: usize,
            completed: bool,
            kind: &'static str,
        }
        #[derive(Serialize)]
        struct InspectState {
            #[serde(rename = "hasOpfs")]
            has_opfs: bool,
            #[serde(rename = "macLike")]
            mac_like: bool,
            #[serde(rename = "nodeCount")]
            node_count: usize,
            #[serde(rename = "zoomId")]
            zoom_id: String,
            #[serde(rename = "syncTitle")]
            sync_title: String,
            #[serde(rename = "tutorialCount")]
            tutorial_count: usize,
            #[serde(rename = "editTarget")]
            edit_target: Option<String>,
            #[serde(rename = "editText")]
            edit_text: Option<String>,
            rows: Vec<InspectRow>,
        }
        outline
            .read_with(&cx, |o, _| {
                let flat = flowie_core::flatten(&o.ws.tree, o.zoom, &o.view_options());
                let tutorial_count =
                    o.ws.tree
                        .children(ROOT)
                        .iter()
                        .filter(|&&id| {
                            let t = o.ws.tree.get(id).map_or("", |n| n.text.as_str());
                            t.contains("Flowie tutorial") || t.contains("Flowie 教程")
                        })
                        .count();
                let edit_target = o.edit.as_ref().map(|e| match e.target {
                    Target::Text(id) => format!("text:{id}"),
                    Target::Note(id) => format!("note:{id}"),
                    Target::Search => "search".into(),
                    Target::Palette => "palette".into(),
                    Target::Field(_) => "field".into(),
                });
                let edit_text = o.edit.as_ref().map(|e| match e.target {
                    Target::Text(id) => o.ws.tree.get(id).map(|n| n.text.clone()).unwrap_or_default(),
                    Target::Note(id) => o.ws.tree.get(id).map(|n| n.note.clone()).unwrap_or_default(),
                    _ => String::new(),
                });
                let rows = flat
                    .into_iter()
                    .filter_map(|r| {
                        let n = o.ws.tree.get(o.ws.tree.source(r.id))?;
                        let kind = match n.kind {
                            BlockKind::Bullet => "bullet",
                            BlockKind::H1 => "h1",
                            BlockKind::H2 => "h2",
                            BlockKind::H3 => "h3",
                            BlockKind::Paragraph => "paragraph",
                            BlockKind::Todo => "todo",
                            BlockKind::Numbered => "numbered",
                            BlockKind::Quote => "quote",
                            BlockKind::Code => "code",
                            BlockKind::Image => "image",
                        };
                        Some(InspectRow {
                            id: r.id.to_string(),
                            text: n.text.clone(),
                            depth: r.depth as usize,
                            completed: n.completed,
                            kind,
                        })
                    })
                    .collect();
                let state = InspectState {
                    has_opfs: opfs::js_has_opfs(),
                    mac_like: platform::is_mac_like(),
                    node_count: o.ws.tree.len(),
                    zoom_id: o.zoom.to_string(),
                    sync_title: o.sync_status().title,
                    tutorial_count,
                    edit_target,
                    edit_text,
                    rows,
                };
                serde_json::to_string(&state).unwrap_or_default()
            })
            .unwrap_or_default()
    });
    let _ = js_sys::Reflect::set(&window, &"__flowieInspect".into(), inspect.as_ref().unchecked_ref());
    inspect.forget();
}

/// Start the GPUI Canvas browser application. Called by `web/src/main.ts` after OPFS preload.
#[wasm_bindgen]
pub fn start_flowie() {
    gpui_platform::web_init();

    opfs::init_sqlite_and_import_db();
    images::preload();

    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded::<Option<String>>();
    let mut load_error = None;
    let err_tx = save_err_tx.clone();
    let (ws, db_path, meta) = match Workspace::open(Path::new(opfs::DB_NAME), ImageDir::new(PathBuf::from("images")), move |status| {
        let _ = err_tx.unbounded_send(status);
    }) {
        Ok((mut ws, meta)) => {
            ws.image_dir = None;
            opfs::install_commit_hook(ws.writer.as_ref());
            (ws, Some(PathBuf::from(opfs::DB_NAME)), meta)
        }
        Err(err) => {
            opfs::web_error(&format!("flowie: could not load web database: {err}"));
            load_error = Some(err);
            (Workspace::new(Tree::new()), None, Vec::new())
        }
    };

    let config = crate::settings::Config::load(&crate::settings::Config::path(db_path.as_ref()));
    i18n::set(&config.language);
    let load_error =
        load_error.map(
            |e| {
                if e.is_too_new() {
                    i18n::t!("outline.db_too_new").to_string()
                } else {
                    i18n::t!("outline.load_error", error = e)
                }
            },
        );

    let platform = WebPlatform::new_with_backend_and_font_fallback(false, WebBackendPreference::Auto, CanvasFontFallback::EmojiAndCjk);
    let http_client: Arc<dyn HttpClient> = Arc::new(platform.fetch_http_client());
    let app = gpui::Application::with_platform(Rc::new(platform)).with_http_client(http_client).with_assets(Assets);

    app.run(move |cx: &mut App| {
        load_web_fonts(cx);
        ui::prompt::install(cx);

        let outline = crate::init_outline(ws, db_path, meta, config, load_error, save_err_tx, save_err_rx, false, cx);
        outline.update(cx, |o, cx| {
            if let Some(id) = zoom_from_location_hash() {
                if id != o.zoom {
                    o.zoom_to(id, cx);
                }
            }
        });
        opfs::flush_db_to_opfs();

        let outline_for_win = outline.clone();
        if let Ok(handle) = cx.open_window(WindowOptions::default(), move |_, _| outline_for_win) {
            let _ = handle.update(cx, |o, window, cx| {
                o.attach_window(window, cx);
            });
        }

        attach_browser_listeners(outline.downgrade(), cx.to_async());
        stars::start_fetch(outline.downgrade(), cx.to_async(), cx.http_client());
    });
}
