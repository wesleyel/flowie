//! Inline image previews. Paths in a document are local blob references, never URLs.
use flowie_doc::api::ImageView;
use rune::{Cursor, El, Image, ImageLimits, SurfaceFit, Tx, el, row, text};

use crate::{
    State,
    styles::{Palette, font, icon},
};

pub(crate) fn picture(s: &State, _id: &str, info: &ImageView, p: Palette, max_w: f32) -> El {
    if !max_w.is_finite() || max_w < 1. {
        return el().size(0., 0.);
    }

    #[cfg(not(target_family = "wasm"))]
    if let Some(preview) = native::preview(s, info, p, max_w) {
        return preview;
    }
    #[cfg(target_family = "wasm")]
    if let Some(preview) = browser::preview(s, _id, info, p, max_w) {
        return preview;
    }

    notice(s.tr("Image unavailable on this device", "本设备没有这张图片"), "image", p, max_w).role("img")
}

fn notice(label: &'static str, glyph: &'static str, p: Palette, max_w: f32) -> El {
    let w = max_w.min(288.);
    let base = row().size(w, 44.).max_w(max_w).self_start().center_y().fill(p.rail).border(1., p.line).radius(10.).label(label);
    if w < 96. {
        return base.center().child(icon(glyph, w.min(17.), p.muted));
    }
    base.px(12.)
        .gap(9.)
        .child(icon(glyph, 17., p.muted))
        .child(text(label).font(font(14., 440.)).color(p.muted).min_w(0.).shrink().truncate())
}

#[cfg(not(target_family = "wasm"))]
pub(crate) type Cache = std::cell::RefCell<Option<(std::path::PathBuf, rune::ImageCache)>>;

#[cfg(any(target_family = "wasm", test))]
mod browser;
#[cfg(target_family = "wasm")]
pub(crate) use browser::Cache;

pub(crate) fn bounds(w: u32, h: u32, available: f32) -> (f32, f32) {
    let (w, h) = if w == 0 || h == 0 { (360., 202.) } else { (w as f32, h as f32) };
    let scale = (available.min(720.) / w).min(440. / h).min(1.);
    ((scale * w).max(1.).min(available), (scale * h).max(1.))
}

const PREVIEW_SIDE: u32 = 1536;
const SOURCE_SIDE: u32 = 8192;
const SOURCE_PIXELS: u64 = 24_000_000;

const LIMITS: ImageLimits = ImageLimits::new()
    .with_max_encoded_bytes(flowie_core::images::MAX_BYTES as u64)
    .with_max_source_side(SOURCE_SIDE)
    .with_max_source_pixels(SOURCE_PIXELS)
    .with_max_source_alloc(96 << 20)
    .with_max_side(PREVIEW_SIDE)
    .with_max_pixels((PREVIEW_SIDE as u64).pow(2))
    .with_max_alloc(16 << 20)
    .with_first_frame_only(true)
    .with_mips(false);

fn fits_source(w: u32, h: u32) -> bool {
    w.max(h) <= SOURCE_SIDE && u64::from(w) * u64::from(h) <= SOURCE_PIXELS
}

fn decoder(app: Option<rune::AppHandle<State>>) -> rune::ImageCache {
    let wake = std::sync::Arc::new(move || {
        // Pixels refresh on their own, but an error also changes the row UI.
        if let Some(app) = &app {
            app.update(|_, _| {});
        }
    });
    rune::ImageCache::new(wake).with_default_limits(LIMITS)
}

fn retry(s: &State, p: Palette, max_w: f32, request: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let label = s.tr("Image unavailable · Retry", "无法显示图片，点按重试");
    notice(label, "refresh-cw", p, max_w)
        .role("button")
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .hover_fill(p.hover)
        .press_fill(p.selected)
        .focus_ring(2., -2., p.accent)
        .on_press(request)
}

fn render(s: &State, info: &ImageView, image: Option<&Image>, p: Palette, max_w: f32) -> El {
    // Older or newly synced rows may not have dimensions in the blob table.
    let (w, h) = match image.and_then(Image::size) {
        Some([width, height]) if info.width == 0 || info.height == 0 => bounds(width, height, max_w),
        _ => bounds(info.width, info.height, max_w),
    };
    let pending = !image.is_some_and(Image::is_ready);
    let label = if pending { s.tr("Loading image", "正在载入图片") } else { s.tr("Image", "图片") };
    let mut view = el().size(w, h).max_w(max_w).self_start().radius(9_f32.min(w.min(h) * 0.1)).role("img").label(label).busy(pending);
    if let Some(image) = image {
        view = view.pixels_fit(image.pixels(), SurfaceFit::Fit);
    }
    if pending {
        view = view.fill(p.rail);
    }
    view
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::{
        fs::File,
        io::Read,
        path::{Path, PathBuf},
        sync::Arc,
    };

    use flowie_core::images::{self, ImageDir};
    use rune::{ImageCache, ImageError, ImageId};

    use super::*;

    // Rune keeps weak entries. Mounted rows hold the actual pixels, so removing a
    // row releases the preview. Never share cached handles across notebook roots.
    fn image_cache(root: &Path, app: Option<rune::AppHandle<State>>) -> (PathBuf, ImageCache) {
        (root.to_owned(), decoder(app))
    }

    fn asset(dir: &ImageDir, source: &Path) -> Option<(ImageId, PathBuf)> {
        let name = source.file_name()?.to_str()?;
        let path = dir.path(name)?; // checks the full ASCII hash and extension
        if path != source {
            return None;
        }
        let mut digest = [0; 32];
        for (i, byte) in digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&name[2 * i..2 * i + 2], 16).ok()?;
        }
        Some((digest, path))
    }

    // This runs on Rune's fetch pool. Bound the read even if a file grows between
    // stat and read, and verify the blob before sending any data to the decoder.
    fn read(root: &Path, path: &Path, max: usize) -> Result<Arc<[u8]>, ImageError> {
        let missing = |_: std::io::Error| ImageError("Missing attachment".into());
        let invalid = || ImageError("Invalid attachment".into());
        let resolved = path.canonicalize().map_err(missing)?;
        if !resolved.starts_with(root.canonicalize().map_err(missing)?) || !resolved.is_file() {
            return Err(invalid());
        }
        let file = File::open(resolved).map_err(missing)?;
        let len = file.metadata().map_err(missing)?.len();
        let limit = max.min(images::MAX_BYTES);
        if len == 0 || len > limit as u64 {
            return Err(invalid());
        }
        let mut bytes = Vec::with_capacity(len as usize);
        file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(missing)?;
        if bytes.len() > limit {
            return Err(invalid());
        }
        let info = images::info(&bytes).map_err(|_| invalid())?;
        if path.file_name().and_then(|name| name.to_str()) != Some(info.name.as_str()) || !fits_source(info.width, info.height) {
            return Err(invalid());
        }
        Ok(Arc::from(bytes))
    }

    fn request(cache: &ImageCache, root: PathBuf, key: ImageId, path: PathBuf, longest: f32) -> Image {
        // Round up in physical-pixel buckets to avoid decoding on every window resize.
        let pixels = ((longest * 2. / 128.).ceil() * 128.).clamp(128., PREVIEW_SIDE as f32);
        cache.fetch_keyed_scaled(key, pixels, 1., move |limit| read(&root, &path, limit))
    }

    pub(super) fn preview(s: &State, info: &ImageView, p: Palette, max_w: f32) -> Option<El> {
        let dir = s.doc.ws.image_dir.as_ref()?;
        let (key, path) = asset(dir, Path::new(info.path.as_deref()?))?;
        let (w, h) = bounds(info.width, info.height, max_w);
        let image = {
            let mut slot = s.images.borrow_mut();
            if slot.as_ref().is_some_and(|(root, _)| root != dir.root()) {
                *slot = None;
            }
            let (root, cache) = slot.get_or_insert_with(|| image_cache(dir.root(), s.app_handle.clone()));
            request(cache, root.clone(), key, path, w.max(h))
        };

        if image.error().is_some() {
            // Retaining the failed handle prevents a retry loop on every redraw.
            return Some(retry(s, p, max_w, move |s, _| {
                if let Some((_, cache)) = s.images.borrow().as_ref() {
                    cache.evict(image.id());
                }
            }));
        }
        Some(render(s, info, Some(&image), p, max_w))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn fits_without_cropping_or_enlarging_small_images() {
            assert_eq!(bounds(40, 30, 600.), (40., 30.));
            assert_eq!(bounds(1200, 600, 232.), (232., 116.));
            assert_eq!(bounds(1200, 600, 3000.), (720., 360.));
            assert_eq!(bounds(500, 1000, 400.), (220., 440.));
            assert_eq!(bounds(0, 0, 180.), (180., 101.));
            assert_eq!(bounds(1, u32::MAX, 100.), (1., 440.));

            let mut s = State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false);
            s.prefs.zh = true;
            let info = ImageView { path: None, width: 150, height: 80 };
            let palette = Palette::new(&s.prefs);
            assert_eq!(picture(&s, "", &info, palette, 72.).label_ref(), Some("本设备没有这张图片"));
            assert!(picture(&s, "", &info, palette, f32::NAN).label_ref().is_none());
        }

        #[test]
        fn verifies_directory_payload_and_read_limit() {
            let temp = tempfile::tempdir().unwrap();
            let dir = ImageDir::new(temp.path().join("images"));
            let bytes = rune::encode_png_rgba8(1, 1, &[15, 42, 211, 255]).unwrap();
            let info = dir.put(&bytes).unwrap();
            let path = dir.path(&info.name).unwrap();
            assert!(asset(&dir, &temp.path().join(&info.name)).is_none());
            assert!(asset(&dir, Path::new("../private.png")).is_none());
            assert!(read(dir.root(), &path, bytes.len() - 1).is_err());
            assert_eq!(read(dir.root(), &path, bytes.len()).unwrap().as_ref(), bytes.as_slice());
            let other = rune::encode_png_rgba8(1, 1, &[255, 0, 0, 255]).unwrap();
            std::fs::write(&path, other).unwrap();
            assert!(read(dir.root(), &path, images::MAX_BYTES).is_err());
        }

        #[test]
        fn cached_decode_reuses_live_pixels_and_can_retry_missing_file() {
            let temp = tempfile::tempdir().unwrap();
            let dir = ImageDir::new(temp.path().join("images"));
            let bytes = rune::encode_png_rgba8(4, 3, &[200; 48]).unwrap();
            let info = images::info(&bytes).unwrap();
            let path = dir.path(&info.name).unwrap();
            let (key, path) = asset(&dir, &path).unwrap();
            let (root, cache) = image_cache(dir.root(), None);
            let fetch = || request(&cache, root.clone(), key, path.clone(), 4.);
            let failed = fetch();
            assert!(failed.wait().is_err());
            dir.put(&bytes).unwrap();
            assert!(cache.evict(failed.id()));
            let live = fetch();
            assert_eq!(live.wait().unwrap(), [4, 3]);
            std::fs::write(&path, b"broken").unwrap();
            assert!(fetch().wait().is_ok());
            assert!(cache.evict(live.id()));
            assert!(fetch().wait().is_err());
        }

        #[test]
        fn rejects_oversized_headers_before_decode() {
            let temp = tempfile::tempdir().unwrap();
            let dir = ImageDir::new(temp.path().join("images"));
            let huge = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8000" height="8000"/>"#;
            let info = dir.put(huge).unwrap();
            assert!(read(dir.root(), &dir.path(&info.name).unwrap(), images::MAX_BYTES).is_err());

            // A valid hash and dimensions are insufficient for truncated files.
            let bytes = rune::encode_png_rgba8(1, 1, &[33; 4]).unwrap();
            let truncated = dir.put(&bytes[..33]).unwrap();
            let (key, path) = asset(&dir, &dir.path(&truncated.name).unwrap()).unwrap();
            let (root, cache) = image_cache(dir.root(), None);
            assert!(request(&cache, root, key, path, 16.).wait().is_err());
        }
    }
}
