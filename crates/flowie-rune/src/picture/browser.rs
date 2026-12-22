//! Keep decoded images alive only while at least one mounted row needs them.
//! Mirrors and identical attachments share a read. Tickets make a late read
//! harmless after a row is removed, the notebook changes, or the user retries.
use std::{collections::HashMap, sync::Arc};

use flowie_core::images;
use rune::ImageCache;
#[cfg(target_family = "wasm")]
use wasm_bindgen_futures::spawn_local;

use super::*;

#[derive(Default)]
pub(crate) struct Cache {
    decoder: Option<ImageCache>,
    visible: HashMap<String, Entry>,
}

#[derive(Default)]
struct Entry {
    mounted: usize,
    known_size: bool,
    ticket: Arc<()>,
    status: Status,
}

#[derive(Default)]
enum Status {
    #[default]
    Reading,
    Missing,
    Loaded(Image),
}

impl Cache {
    fn mount(&mut self, name: &str, known_size: bool) -> Option<Arc<()>> {
        let entry = self.visible.entry(name.to_owned()).or_default();
        entry.mounted += 1;
        // A pull may supply the attachment after its row has already mounted.
        // Replace an old missing/pending read only once across all mirrors.
        let arrived = known_size && !entry.known_size && !matches!(entry.status, Status::Loaded(_));
        entry.known_size |= known_size;
        if arrived && entry.mounted > 1 {
            entry.ticket = Arc::new(());
            entry.status = Status::Reading;
        }
        (entry.mounted == 1 || arrived).then(|| entry.ticket.clone())
    }

    fn unmount(&mut self, name: &str) {
        if let Some(entry) = self.visible.get_mut(name) {
            entry.mounted = entry.mounted.saturating_sub(1);
            if entry.mounted == 0 {
                self.visible.remove(name);
            }
        }
    }

    fn restart(&mut self, name: &str) -> Option<Arc<()>> {
        let entry = self.visible.get_mut(name)?;
        if let Status::Loaded(image) = &entry.status
            && let Some(cache) = &self.decoder
        {
            cache.evict(image.id());
        }
        entry.ticket = Arc::new(());
        entry.status = Status::Reading;
        Some(entry.ticket.clone())
    }

    fn receive(&mut self, name: &str, ticket: &Arc<()>, bytes: Option<Vec<u8>>, app: Option<rune::AppHandle<State>>) -> bool {
        let Some(entry) = self.visible.get_mut(name).filter(|e| Arc::ptr_eq(&e.ticket, ticket)) else { return false };
        entry.status = match bytes.filter(|b| images::sniff(b).is_some_and(|(_, _, w, h)| fits_source(w, h))) {
            Some(bytes) => {
                let cache = self.decoder.get_or_insert_with(|| decoder(app));
                Status::Loaded(cache.load_scaled_with_limits(bytes, PREVIEW_SIDE as f32, 1., LIMITS))
            }
            None => Status::Missing,
        };
        true
    }
}

#[cfg(target_family = "wasm")]
fn request(s: &mut State, name: String, ticket: Arc<()>) {
    let Some(handle) = s.app_handle.clone() else {
        s.images.receive(&name, &ticket, None, None);
        return;
    };
    spawn_local(async move {
        let bytes = crate::web::images::read(&name).await.ok().flatten();
        handle.update_if(move |s, _| s.images.receive(&name, &ticket, bytes, s.app_handle.clone()));
    });
}

#[cfg(target_family = "wasm")]
pub(super) fn preview(s: &State, id: &str, info: &ImageView, p: Palette, max_w: f32) -> Option<El> {
    // Derive the key from the actual content record. Never fetch a path or
    // URL found in an imported notebook.
    let tree = &s.doc.ws.tree;
    let name = &tree.get(tree.source(id.parse().ok()?))?.image;
    if !images::is_name(name) {
        return None;
    }
    let status = s.images.visible.get(name).map(|e| &e.status);
    let image = match status {
        Some(Status::Loaded(image)) if image.error().is_none() => render(s, info, Some(image), p, max_w),
        Some(Status::Missing | Status::Loaded(_)) => {
            let key = name.clone();
            retry(s, p, max_w, move |s, _| {
                if let Some(ticket) = s.images.restart(&key) {
                    request(s, key.clone(), ticket);
                }
            })
        }
        _ => render(s, info, None, p, max_w),
    };
    let attach = name.clone();
    let detach = name.clone();
    let known_size = info.width != 0 && info.height != 0;
    let image = image
        .key(if known_size { name.clone() } else { format!("pending-{name}") })
        .on_mount(move |s: &mut State, tx| {
            if let Some(ticket) = s.images.mount(&attach, known_size) {
                request(s, attach.clone(), ticket);
            }
            tx.live_only();
        })
        .on_unmount(move |s: &mut State, tx| {
            s.images.unmount(&detach);
            tx.live_only();
        });
    // The parent has a stable row key. A changed attachment gets its own
    // mount lifecycle even when its row ID and caption are unchanged.
    Some(row().self_start().max_w(max_w).child(image))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn mirrors_share_one_decode_and_rapid_remounts_ignore_old_reads() {
        let bytes = rune::encode_png_rgba8(4, 3, &[110; 48]).unwrap();
        let name = images::info(&bytes).unwrap().name;
        let mut cache = Cache::default();
        let old = cache.mount(&name, false).unwrap();
        assert!(cache.mount(&name, false).is_none());
        cache.unmount(&name);
        assert!(cache.receive(&name, &old, None, None));
        let retry = cache.restart(&name).unwrap();
        assert!(!cache.receive(&name, &old, None, None));
        cache.unmount(&name);
        assert!(cache.visible.is_empty());
        let current = cache.mount(&name, true).unwrap();
        assert!(!cache.receive(&name, &retry, None, None));
        assert!(cache.receive(&name, &current, Some(bytes), None));
        let Status::Loaded(image) = &cache.visible[&name].status else { panic!("image missing") };
        assert_eq!(image.wait().unwrap(), [4, 3]);
        cache.unmount(&name);
        assert!(cache.visible.is_empty());
    }

    #[test]
    fn a_large_header_never_reaches_the_browser_decoder() {
        let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="7000" height="7000"/>"#.to_vec();
        let name = images::info(&bytes).unwrap().name;
        let mut cache = Cache::default();
        let token = cache.mount(&name, true).unwrap();
        assert!(cache.receive(&name, &token, Some(bytes), None));
        assert!(matches!(cache.visible[&name].status, Status::Missing));
        assert!(cache.decoder.is_none());
    }

    #[test]
    fn late_synced_metadata_retries_an_existing_missing_image_only_once() {
        let bytes = rune::encode_png_rgba8(4, 3, &[120; 48]).unwrap();
        let name = images::info(&bytes).unwrap().name;
        let mut cache = Cache::default();
        let missing = cache.mount(&name, false).unwrap();
        assert!(cache.receive(&name, &missing, None, None));
        let current = cache.mount(&name, true).unwrap();
        assert!(cache.mount(&name, true).is_none());
        assert!(!cache.receive(&name, &missing, None, None));
        assert!(cache.receive(&name, &current, Some(bytes), None));
        let Status::Loaded(image) = &cache.visible[&name].status else { panic!("image missing") };
        assert_eq!(image.wait().unwrap(), [4, 3]);
    }
}
