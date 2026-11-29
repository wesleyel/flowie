use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::Context;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::host::{OpenSpec, PickedFile, SaveError, SaveSpec};
use crate::outline::Outline;

pub fn pick(
    spec: OpenSpec,
    cx: &mut Context<Outline>,
    on_pick: impl FnOnce(Vec<PickedFile>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("input") else { return };
    let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() else { return };
    input.set_type("file");
    input.set_accept(spec.accept);
    input.set_multiple(spec.multiple);

    let (tx, rx) = futures::channel::oneshot::channel::<Vec<(String, Vec<u8>)>>();
    let tx = Rc::new(RefCell::new(Some(tx)));

    let input_for_change = input.clone();
    let tx_change = Rc::clone(&tx);
    let on_change = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        let Some(files) = input_for_change.files() else {
            if let Some(tx) = tx_change.borrow_mut().take() {
                let _ = tx.send(Vec::new());
            }
            return;
        };
        let mut selected = Vec::new();
        for i in 0..files.length() {
            if let Some(f) = files.item(i) {
                selected.push(f);
            }
        }
        let tx_inner = Rc::clone(&tx_change);
        wasm_bindgen_futures::spawn_local(async move {
            let mut out = Vec::with_capacity(selected.len());
            for file in selected {
                if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                    out.push((file.name(), bytes));
                }
            }
            if let Some(tx) = tx_inner.borrow_mut().take() {
                let _ = tx.send(out);
            }
        });
    });

    let tx_cancel = Rc::clone(&tx);
    let on_cancel = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if let Some(tx) = tx_cancel.borrow_mut().take() {
            let _ = tx.send(Vec::new());
        }
    });

    let _ = input.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
    let _ = input.add_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
    input.click();

    cx.spawn(async move |this, cx| {
        let _keep = (on_change, on_cancel, input);
        if let Ok(files) = rx.await {
            if !files.is_empty() {
                let picked = files.into_iter().map(|(name, bytes)| PickedFile::Bytes { name, bytes }).collect();
                let _ = this.update(cx, |this, cx| on_pick(picked, this, cx));
            }
        }
    })
    .detach();
}

pub fn save(
    spec: SaveSpec,
    bytes: Vec<u8>,
    _extra_images: Vec<(PathBuf, String)>,
    cx: &mut Context<Outline>,
    on_done: impl FnOnce(Result<String, SaveError>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let result = download_bytes(&spec.file_name, &bytes, spec.mime).map(|()| spec.file_name).map_err(SaveError::Write);
    cx.spawn(async move |this, cx| {
        let _ = this.update(cx, |this, cx| on_done(result, this, cx));
    })
    .detach();
}

fn download_bytes(filename: &str, bytes: &[u8], mime: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let doc = window.document().ok_or("no document")?;
    let array = js_sys::Array::new();
    let uint8 = js_sys::Uint8Array::from(bytes);
    array.push(&uint8.buffer());
    let props = web_sys::BlobPropertyBag::new();
    props.set_type(mime);
    let blob = web_sys::Blob::new_with_buffer_source_sequence_and_options(&array, &props).map_err(|e| format!("{e:?}"))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;
    let anchor: web_sys::HtmlAnchorElement =
        doc.create_element("a").map_err(|e| format!("{e:?}"))?.dyn_into().map_err(|e| format!("{e:?}"))?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.click();
    let url_to_revoke = url.clone();
    let revoke = Closure::once(move || {
        let _ = web_sys::Url::revoke_object_url(&url_to_revoke);
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.as_ref().unchecked_ref(), 1000);
    revoke.forget();
    Ok(())
}
