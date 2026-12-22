//! Look up stored images on the UI thread. Only the selected folder can supply new files.
use super::State;
use flowie_agent::{
    document::Document,
    folder,
    image_codec::{self, ImageTarget, ReadImageOptions},
};
use flowie_core::{
    BlockKind, ROOT,
    images::{self, BlobInfo, ImageDir},
    io,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn targets(s: &State, args: &Value) -> Result<(Vec<ImageTarget>, ReadImageOptions), String> {
    let ids = args["ids"].as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(&args["id"]));
    if !(1..=image_codec::MAX_IMAGES_PER_CALL).contains(&ids.len()) {
        return Err("Expected 1–5 image ids.".into());
    }
    let mut targets = Vec::with_capacity(ids.len());
    for raw in ids {
        let id = s.existing(raw.as_str().ok_or("Expected an image id.")?)?;
        if id == ROOT {
            return Err("Home is not an image.".into());
        }
        let node = s.doc.ws.tree.content(id);
        if node.kind != BlockKind::Image || node.image.is_empty() {
            return Err(format!("id:{} is not an image.", s.sid(id)));
        }
        targets.push(ImageTarget {
            short_id: s.sid(id),
            caption: s.shorten_links(&node.text),
            path: s.doc.ws.image_dir.as_ref().and_then(|d| d.path(&node.image)),
        });
    }
    Ok((
        targets,
        ReadImageOptions {
            max_edge: image_codec::clamp_max_edge(args["max_edge"].as_u64()),
            include_source: args["include_source"].as_bool().unwrap_or(false),
        },
    ))
}

pub(super) fn requested(method: &str, args: &Value) -> Result<HashSet<String>, String> {
    let mut files = HashSet::new();
    if method == "attach_image" {
        files.insert(args["path"].as_str().ok_or("Expected an image path.")?.to_owned());
    } else if let Some(ops) = args["ops"].as_array() {
        for op in ops {
            let Some(raw) = op["markdown"].as_str() else { continue };
            let parsed = io::parse_document(raw);
            let mut stack: Vec<_> = parsed.items.iter().collect();
            while let Some(item) = stack.pop() {
                if item.kind == BlockKind::Image && !item.image.is_empty() {
                    files.insert(item.image.clone());
                }
                stack.extend(&item.children);
            }
        }
    }
    Ok(files)
}

pub(super) struct Source {
    folder: Option<PathBuf>,
    store: ImageDir,
    instance: u64,
}

#[derive(Default)]
pub(super) struct Files {
    source: Option<Source>,
    blobs: HashMap<String, BlobInfo>,
}

impl Source {
    pub(super) fn new(s: &State) -> Result<Self, String> {
        Ok(Self {
            folder: s.prefs.agent.folder.clone(),
            store: s.doc.ws.image_dir.clone().ok_or("This notebook has no image store.")?,
            instance: s.doc.ws.tree.instance_id(),
        })
    }

    pub(super) fn prepare(self, paths: HashSet<String>, active: &AtomicBool) -> Result<Files, String> {
        let mut blobs = HashMap::new();
        for path in paths {
            if !active.load(Ordering::Acquire) {
                return Err("MCP access changed.".into());
            }
            if self.store.has(&path) {
                continue;
            }
            let root = self.folder.as_ref().ok_or("Choose an image folder in Flowie Rune Settings first.")?;
            let bytes = folder::read_file_in(root, &path, images::MAX_BYTES)?;
            if !active.load(Ordering::Acquire) {
                return Err("MCP access changed.".into());
            }
            let info = self.store.put(&bytes).map_err(|e| e.to_string())?;
            blobs.insert(path, info);
        }
        Ok(Files { source: Some(self), blobs })
    }
}

impl Files {
    pub(super) fn check(&self, s: &State) -> Result<(), String> {
        if self.source.as_ref().is_some_and(|src| src.instance != s.doc.ws.tree.instance_id() || src.folder != s.prefs.agent.folder) {
            return Err("The active notebook or image folder changed.".into());
        }
        Ok(())
    }

    pub(super) fn name(&self, s: &State, path: &str) -> Result<String, String> {
        if let Some(blob) = self.blobs.get(path) {
            return Ok(blob.name.clone());
        }
        if images::is_name(path) && s.doc.ws.blobs.contains_key(path) {
            return Ok(path.to_owned());
        }
        Err("No image with that path was prepared.".into())
    }

    pub(super) fn apply(&self, s: &State, items: &mut [io::Item]) -> Result<(), String> {
        let mut stack: Vec<_> = items.iter_mut().collect();
        while let Some(item) = stack.pop() {
            if item.kind == BlockKind::Image {
                item.image = self.name(s, &item.image)?;
            }
            stack.extend(&mut item.children);
        }
        Ok(())
    }

    pub(super) fn record(self, s: &mut State) {
        for info in self.blobs.into_values() {
            s.doc.ws.record_blob(info);
        }
    }
}
