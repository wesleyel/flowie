//! Image preparation for MCP `read_image`: downscaling, SVG rasterization,
//! size-capped encoding, optional SVG XML source attachment, and RFC 4648
//! base64 encoding. Runs off the UI thread.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, GenericImageView, ImageEncoder, Rgb, RgbImage, RgbaImage};
use serde_json::{json, Value};

/// Default maximum edge in pixels for images returned over MCP.
pub const DEFAULT_MAX_EDGE: u32 = 1568;
/// Minimum allowed `max_edge` value.
pub const MIN_MAX_EDGE: u32 = 64;
/// Maximum allowed `max_edge` value.
pub const MAX_MAX_EDGE: u32 = 2048;
/// Per-image raw byte cap before base64 encoding (~2 MB as base64).
pub const MAX_IMAGE_BYTES: usize = 1_500_000;
/// Cumulative raw byte cap across all images in a single `read_image` call.
pub const MAX_TOTAL_BYTES: usize = 4_000_000;
/// Maximum number of image bullets accepted in a single `read_image` call.
pub const MAX_IMAGES_PER_CALL: usize = 5;
/// Maximum UTF-8 byte length for SVG XML source returned when `include_source` is true.
pub const MAX_SVG_BYTES: usize = 256 * 1024;

/// A resolved image bullet to read off the UI thread.
#[derive(Debug, Clone)]
pub struct ImageTarget {
    pub short_id: String,
    pub caption: String,
    pub path: Option<PathBuf>,
}

/// Caller options for `read_image`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadImageOptions {
    pub max_edge: u32,
    pub include_source: bool,
}

impl Default for ReadImageOptions {
    fn default() -> Self {
        Self { max_edge: DEFAULT_MAX_EDGE, include_source: false }
    }
}

/// Optional UTF-8 XML source returned alongside a rasterized SVG when `include_source: true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvgSource {
    pub source: String,
    pub truncated: bool,
    pub raw_bytes: usize,
}

/// Prepared payload for one image bullet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedImage {
    pub orig_mime: &'static str,
    pub mime: &'static str,
    pub data_base64: String,
    pub orig_width: u32,
    pub orig_height: u32,
    pub width: u32,
    pub height: u32,
    pub raw_bytes: usize,
    pub resized: bool,
    pub transcoded: bool,
    pub svg_source: Option<SvgSource>,
}

/// Clamp caller-supplied `max_edge` to the safe MCP bounds.
pub fn clamp_max_edge(max_edge: Option<u64>) -> u32 {
    max_edge.map(|v| v.clamp(MIN_MAX_EDGE as u64, MAX_MAX_EDGE as u64) as u32).unwrap_or(DEFAULT_MAX_EDGE)
}

/// Standard RFC 4648 base64 encoding with `=` padding.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Prepare raw stored image bytes for MCP delivery using the default per-image byte cap.
pub fn encode_image_bytes(bytes: &[u8], opts: ReadImageOptions) -> Result<EncodedImage, String> {
    encode_image_bytes_with_limit(bytes, opts, MAX_IMAGE_BYTES)
}

/// Prepare raw stored image bytes with an explicit raw-byte cap (exposed for deterministic tests).
pub fn encode_image_bytes_with_limit(bytes: &[u8], opts: ReadImageOptions, max_bytes: usize) -> Result<EncodedImage, String> {
    let max_edge = opts.max_edge.clamp(MIN_MAX_EDGE, MAX_MAX_EDGE);
    let (_ext, orig_mime, orig_w, orig_h) =
        flowie_core::images::sniff(bytes).ok_or_else(|| "stored image is corrupted or unsupported".to_string())?;

    if orig_mime == "image/svg+xml" {
        let svg_source = if opts.include_source { Some(extract_svg_source(bytes)?) } else { None };
        let rendered = rasterize_svg(bytes, max_edge)?;
        let mut encoded = encode_dynamic_image(&rendered, orig_mime, orig_w, orig_h, max_edge, max_bytes)?;
        encoded.svg_source = svg_source;
        return Ok(encoded);
    }

    // Fast pass-through when already within both edge and byte limits.
    if orig_w <= max_edge && orig_h <= max_edge && bytes.len() <= max_bytes {
        return Ok(EncodedImage {
            orig_mime,
            mime: orig_mime,
            data_base64: base64_encode(bytes),
            orig_width: orig_w,
            orig_height: orig_h,
            width: orig_w,
            height: orig_h,
            raw_bytes: bytes.len(),
            resized: false,
            transcoded: false,
            svg_source: None,
        });
    }

    let decoded = image::load_from_memory(bytes).map_err(|e| format!("could not decode image: {e}"))?;
    encode_dynamic_image(&decoded, orig_mime, orig_w, orig_h, max_edge, max_bytes)
}

fn extract_svg_source(bytes: &[u8]) -> Result<SvgSource, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "SVG image is not valid UTF-8".to_string())?;
    if text.len() <= MAX_SVG_BYTES {
        Ok(SvgSource { source: text.to_string(), truncated: false, raw_bytes: bytes.len() })
    } else {
        let end = text.floor_char_boundary(MAX_SVG_BYTES);
        Ok(SvgSource { source: text[..end].to_string(), truncated: true, raw_bytes: bytes.len() })
    }
}

fn system_fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTDB: LazyLock<Arc<resvg::usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    });
    Arc::clone(&FONTDB)
}

fn rasterize_svg(bytes: &[u8], max_edge: u32) -> Result<DynamicImage, String> {
    let default_selector = resvg::usvg::FontResolver::default_font_selector();
    let font_resolver = resvg::usvg::FontResolver {
        select_font: Box::new(move |font, db| {
            default_selector(font, db).or_else(|| {
                let sans = resvg::usvg::fontdb::Query { families: &[resvg::usvg::fontdb::Family::SansSerif], ..Default::default() };
                db.query(&sans).or_else(|| db.faces().next().map(|f| f.id))
            })
        }),
        select_fallback: resvg::usvg::FontResolver::default_fallback_selector(),
    };
    let opts = resvg::usvg::Options {
        fontdb: system_fontdb(),
        font_resolver,
        // Never resolve arbitrary filesystem paths from SVG `<image href="…">`; embedded `data:` URIs still work.
        resources_dir: None,
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: resvg::usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(bytes, &opts).map_err(|e| format!("could not parse SVG image: {e}"))?;
    let size = tree.size();
    let (svg_w, svg_h) = (size.width(), size.height());
    if !svg_w.is_finite() || !svg_h.is_finite() || svg_w <= 0.0 || svg_h <= 0.0 {
        return Err("SVG image has invalid dimensions".to_string());
    }
    let max_dim = svg_w.max(svg_h);
    let scale = if max_dim > max_edge as f32 { max_edge as f32 / max_dim } else { 1.0 };
    let w = (svg_w * scale).round().clamp(1.0, max_edge as f32) as u32;
    let h = (svg_h * scale).round().clamp(1.0, max_edge as f32) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(|| format!("could not allocate {w}×{h} pixmap for SVG"))?;
    // Composite onto opaque white so dark-stroke / transparent-canvas diagrams remain legible to vision models.
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let transform = resvg::tiny_skia::Transform::from_scale(w as f32 / svg_w, h as f32 / svg_h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Every pixel has alpha == 255 after filling with opaque white, so premultiplied RGBA equals straight RGBA.
    let img = RgbaImage::from_raw(w, h, pixmap.take()).ok_or_else(|| "could not convert rendered SVG pixmap to image".to_string())?;
    Ok(DynamicImage::ImageRgba8(img))
}

fn encode_dynamic_image(
    decoded: &DynamicImage,
    orig_mime: &'static str,
    orig_w: u32,
    orig_h: u32,
    max_edge: u32,
    max_bytes: usize,
) -> Result<EncodedImage, String> {
    let (dw, dh) = decoded.dimensions();
    let initial_edge = max_edge.min(dw.max(dh)).max(MIN_MAX_EDGE);
    let mut edge = initial_edge;
    let prefer_png = orig_mime != "image/jpeg";

    loop {
        let scaled = if dw > edge || dh > edge { decoded.resize(edge, edge, FilterType::CatmullRom) } else { decoded.clone() };
        let (w, h) = scaled.dimensions();
        let resized = w != orig_w || h != orig_h;

        if prefer_png && edge == initial_edge {
            if let Ok(png_bytes) = encode_png(&scaled) {
                if png_bytes.len() <= max_bytes {
                    return Ok(EncodedImage {
                        orig_mime,
                        mime: "image/png",
                        data_base64: base64_encode(&png_bytes),
                        orig_width: orig_w,
                        orig_height: orig_h,
                        width: w,
                        height: h,
                        raw_bytes: png_bytes.len(),
                        resized,
                        transcoded: orig_mime != "image/png",
                        svg_source: None,
                    });
                }
            }
        }

        let rgb = flatten_to_rgb_on_white(&scaled);
        for quality in [85u8, 75, 60] {
            if let Ok(jpg_bytes) = encode_jpeg(&rgb, quality) {
                if jpg_bytes.len() <= max_bytes {
                    return Ok(EncodedImage {
                        orig_mime,
                        mime: "image/jpeg",
                        data_base64: base64_encode(&jpg_bytes),
                        orig_width: orig_w,
                        orig_height: orig_h,
                        width: w,
                        height: h,
                        raw_bytes: jpg_bytes.len(),
                        resized,
                        transcoded: orig_mime != "image/jpeg",
                        svg_source: None,
                    });
                }
            }
        }

        let next_edge = (edge * 3) / 4;
        if next_edge < MIN_MAX_EDGE || next_edge >= edge {
            return Err(format!("image exceeds the {} KB MCP size limit even after downscaling", max_bytes / 1024));
        }
        edge = next_edge;
    }
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    PngEncoder::new(&mut out).write_image(&rgba, w, h, ColorType::Rgba8.into()).map_err(|e| e.to_string())?;
    Ok(out)
}

fn flatten_to_rgb_on_white(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = RgbImage::new(w, h);
    for (x, y, px) in rgba.enumerate_pixels() {
        let [r, g, b, a] = px.0;
        let alpha = a as u16;
        let inv = 255 - alpha;
        let blend = |c: u8| ((c as u16 * alpha + 255 * inv + 127) / 255) as u8;
        rgb.put_pixel(x, y, Rgb([blend(r), blend(g), blend(b)]));
    }
    rgb
}

fn encode_jpeg(rgb: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut out), quality);
    enc.encode_image(rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} B")
    }
}

/// Read, encode, and assemble MCP `content` blocks for one or more image bullets.
pub fn build_read_image_blocks(targets: &[ImageTarget], opts: ReadImageOptions) -> Result<Vec<Value>, String> {
    build_read_image_blocks_with_caps(targets, opts, MAX_IMAGE_BYTES, MAX_TOTAL_BYTES)
}

pub fn build_read_image_blocks_with_caps(
    targets: &[ImageTarget],
    opts: ReadImageOptions,
    per_image_cap: usize,
    total_cap: usize,
) -> Result<Vec<Value>, String> {
    if targets.is_empty() {
        return Err("missing `id` or `ids`".into());
    }
    if targets.len() > MAX_IMAGES_PER_CALL {
        return Err(format!("too many images requested ({}); read at most {MAX_IMAGES_PER_CALL} per call", targets.len()));
    }

    let mut content = Vec::with_capacity(targets.len() * 2);
    let mut total_raw_bytes = 0usize;

    for target in targets {
        let Some(path) = &target.path else {
            return Err(format!("Image file for bullet id:{} is missing on this device (it may still be syncing).", target.short_id));
        };
        let bytes = std::fs::read(path)
            .map_err(|_| format!("Image file for bullet id:{} is missing on this device (it may still be syncing).", target.short_id))?;
        let encoded = encode_image_bytes_with_limit(&bytes, opts, per_image_cap)?;
        let caption_part = if target.caption.is_empty() { String::new() } else { format!(" {:?}", target.caption) };

        total_raw_bytes = total_raw_bytes.saturating_add(encoded.raw_bytes);
        if total_raw_bytes > total_cap {
            return Err(format!(
                "combined image payload exceeds the {} total limit; request fewer ids per call or pass a smaller `max_edge`",
                format_bytes(total_cap)
            ));
        }

        let dims = if encoded.resized {
            format!("{}×{} → {}×{}", encoded.orig_width, encoded.orig_height, encoded.width, encoded.height)
        } else {
            format!("{}×{}", encoded.width, encoded.height)
        };
        let origin_note = if encoded.orig_mime == "image/svg+xml" { ", rasterized from image/svg+xml" } else { "" };
        let header = format!(
            "Image [id:{}]{caption_part} — {} {dims} ({}{origin_note})",
            target.short_id,
            encoded.mime,
            format_bytes(encoded.raw_bytes)
        );
        content.push(json!({"type": "text", "text": header}));
        content.push(json!({"type": "image", "data": encoded.data_base64, "mimeType": encoded.mime}));

        if let Some(svg) = encoded.svg_source {
            total_raw_bytes = total_raw_bytes.saturating_add(svg.source.len());
            if total_raw_bytes > total_cap {
                return Err(format!(
                    "combined image payload exceeds the {} total limit; request fewer ids per call or omit `include_source`",
                    format_bytes(total_cap)
                ));
            }
            let note = if svg.truncated {
                format!("truncated to {} of {}", format_bytes(svg.source.len()), format_bytes(svg.raw_bytes))
            } else {
                format_bytes(svg.raw_bytes)
            };
            let text = format!("SVG source [id:{}] ({note}):\n{}", target.short_id, svg.source);
            content.push(json!({"type": "text", "text": text}));
        }
    }

    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn make_png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img: RgbaImage = ImageBuffer::from_fn(w, h, |x, y| {
            let r = ((x * 255) / w.max(1)) as u8;
            let g = ((y * 255) / h.max(1)) as u8;
            let b = (((x + y) * 127) / (w + h).max(1)) as u8;
            Rgba([r, g, b, alpha])
        });
        encode_png(&DynamicImage::ImageRgba8(img)).unwrap()
    }

    fn make_noisy_png(w: u32, h: u32) -> Vec<u8> {
        let mut state: u32 = 0x1234_5678;
        let img: RgbaImage = ImageBuffer::from_fn(w, h, |_, _| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let r = (state >> 24) as u8;
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let g = (state >> 24) as u8;
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let b = (state >> 24) as u8;
            Rgba([r, g, b, 255])
        });
        encode_png(&DynamicImage::ImageRgba8(img)).unwrap()
    }

    fn make_jpeg(w: u32, h: u32) -> Vec<u8> {
        let rgb: RgbImage = ImageBuffer::from_fn(w, h, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, ((x ^ y) % 256) as u8]));
        encode_jpeg(&rgb, 90).unwrap()
    }

    fn base64_decode(input: &str) -> Vec<u8> {
        fn val(b: u8) -> u8 {
            match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => panic!("unexpected base64 byte {b}"),
            }
        }
        let bytes = input.as_bytes();
        let (chunks, rem) = bytes.as_chunks::<4>();
        assert!(rem.is_empty());
        let mut out = Vec::with_capacity(chunks.len() * 3);
        for chunk in chunks {
            let a = val(chunk[0]) as u32;
            let b = val(chunk[1]) as u32;
            let c = if chunk[2] == b'=' { 0 } else { val(chunk[2]) as u32 };
            let d = if chunk[3] == b'=' { 0 } else { val(chunk[3]) as u32 };
            let triple = (a << 18) | (b << 12) | (c << 6) | d;
            out.push(((triple >> 16) & 0xff) as u8);
            if chunk[2] != b'=' {
                out.push(((triple >> 8) & 0xff) as u8);
            }
            if chunk[3] != b'=' {
                out.push((triple & 0xff) as u8);
            }
        }
        out
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn small_png_and_jpeg_pass_through_unchanged() {
        let png = make_png(120, 80, 255);
        let encoded = encode_image_bytes(&png, ReadImageOptions::default()).unwrap();
        assert_eq!(encoded.mime, "image/png");
        assert_eq!((encoded.orig_width, encoded.orig_height, encoded.width, encoded.height), (120, 80, 120, 80));
        assert_eq!(encoded.raw_bytes, png.len());
        assert!(!encoded.resized && !encoded.transcoded);
        assert!(encoded.svg_source.is_none());
        assert_eq!(encoded.data_base64, base64_encode(&png));

        let jpg = make_jpeg(200, 100);
        let encoded = encode_image_bytes(&jpg, ReadImageOptions::default()).unwrap();
        assert_eq!(encoded.mime, "image/jpeg");
        assert!(!encoded.resized && !encoded.transcoded);
    }

    #[test]
    fn oversized_png_downscales_proportionally_and_clamps_max_edge() {
        let png = make_png(600, 300, 255);
        let encoded = encode_image_bytes(&png, ReadImageOptions { max_edge: 200, include_source: false }).unwrap();
        assert_eq!(encoded.mime, "image/png");
        assert_eq!((encoded.orig_width, encoded.orig_height), (600, 300));
        assert_eq!((encoded.width, encoded.height), (200, 100));
        assert!(encoded.resized);

        // max_edge below MIN_MAX_EDGE clamps to MIN_MAX_EDGE.
        let encoded = encode_image_bytes(&png, ReadImageOptions { max_edge: 10, include_source: false }).unwrap();
        assert_eq!(encoded.width, MIN_MAX_EDGE);
        assert_eq!(encoded.height, MIN_MAX_EDGE / 2);
    }

    #[test]
    fn png_exceeding_byte_cap_falls_back_to_jpeg_within_limit() {
        let noisy = make_noisy_png(256, 256);
        assert!(noisy.len() > 60_000, "noisy PNG should be large: {}", noisy.len());
        let cap = 25_000;
        let encoded = encode_image_bytes_with_limit(&noisy, ReadImageOptions { max_edge: 256, include_source: false }, cap).unwrap();
        assert_eq!(encoded.mime, "image/jpeg");
        assert!(encoded.transcoded);
        assert!(encoded.raw_bytes <= cap, "encoded {} > cap {cap}", encoded.raw_bytes);
    }

    #[test]
    fn svg_rasterizes_to_png_by_default_and_respects_max_edge_and_white_background() {
        // Left half red rect, right half transparent (should composite onto opaque white).
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"120\"><rect x=\"0\" y=\"0\" width=\"120\" height=\"120\" fill=\"#ff0000\"/></svg>";
        let encoded = encode_image_bytes(svg, ReadImageOptions::default()).unwrap();
        assert_eq!(encoded.orig_mime, "image/svg+xml");
        assert_eq!(encoded.mime, "image/png");
        assert_eq!((encoded.orig_width, encoded.orig_height, encoded.width, encoded.height), (240, 120, 240, 120));
        assert!(!encoded.resized);
        assert!(encoded.transcoded);
        assert!(encoded.svg_source.is_none(), "default should omit XML source");

        let png_bytes = base64_decode(&encoded.data_base64);
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let img = image::load_from_memory(&png_bytes).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (240, 120));
        assert_eq!(img.get_pixel(30, 60).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(200, 60).0, [255, 255, 255, 255]);

        // Oversized SVG scales proportionally to max_edge.
        let large_svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2400\" height=\"1200\"><rect width=\"2400\" height=\"1200\" fill=\"#00aa44\"/></svg>";
        let scaled = encode_image_bytes(large_svg, ReadImageOptions { max_edge: 300, include_source: false }).unwrap();
        assert_eq!(scaled.mime, "image/png");
        assert_eq!((scaled.orig_width, scaled.orig_height), (2400, 1200));
        assert_eq!((scaled.width, scaled.height), (300, 150));
        assert!(scaled.resized);
        assert!(scaled.svg_source.is_none());

        // Tight byte cap forces fallback/downscale within limit, matching raster behavior.
        let tight_cap = 1_500;
        let capped =
            encode_image_bytes_with_limit(large_svg, ReadImageOptions { max_edge: 300, include_source: false }, tight_cap).unwrap();
        assert!(capped.raw_bytes <= tight_cap, "encoded {} > cap {tight_cap}", capped.raw_bytes);
    }

    #[test]
    fn svg_include_source_attaches_xml_and_caps_at_256kb() {
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"60\"><rect width=\"120\" height=\"60\" fill=\"#224488\"/></svg>";
        let encoded = encode_image_bytes(svg, ReadImageOptions { max_edge: DEFAULT_MAX_EDGE, include_source: true }).unwrap();
        assert_eq!(encoded.mime, "image/png");
        let src = encoded.svg_source.expect("include_source: true returns SVG source");
        assert!(!src.truncated);
        assert_eq!(src.raw_bytes, svg.len());
        assert!(src.source.contains("<rect"));

        let huge_svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\"><!-- {} --><rect width=\"100\" height=\"100\" fill=\"#111\"/></svg>",
            "a".repeat(MAX_SVG_BYTES + 2048)
        );
        let encoded =
            encode_image_bytes(huge_svg.as_bytes(), ReadImageOptions { max_edge: DEFAULT_MAX_EDGE, include_source: true }).unwrap();
        assert_eq!(encoded.mime, "image/png");
        let src = encoded.svg_source.expect("oversized SVG still attaches truncated source");
        assert!(src.truncated);
        assert!(src.source.len() <= MAX_SVG_BYTES);
        assert_eq!(src.raw_bytes, huge_svg.len());
    }

    #[test]
    fn svg_blocks_emit_image_only_by_default_and_extra_text_when_include_source() {
        let dir = std::env::temp_dir().join(format!("flowie-mcp-svg-blocks-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("chart.svg");
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"160\" height=\"80\"><rect width=\"160\" height=\"80\" fill=\"#336699\"/></svg>";
        std::fs::write(&path, svg).unwrap();
        let target = ImageTarget { short_id: "abcd".into(), caption: "Chart".into(), path: Some(path) };

        let default_blocks = build_read_image_blocks(std::slice::from_ref(&target), ReadImageOptions::default()).unwrap();
        assert_eq!(default_blocks.len(), 2, "text header + PNG image block: {default_blocks:?}");
        assert_eq!(default_blocks[0]["type"], "text");
        assert!(default_blocks[0]["text"].as_str().unwrap().contains("image/svg+xml"));
        assert_eq!(default_blocks[1]["type"], "image");
        assert_eq!(default_blocks[1]["mimeType"], "image/png");

        let with_source =
            build_read_image_blocks(&[target], ReadImageOptions { max_edge: DEFAULT_MAX_EDGE, include_source: true }).unwrap();
        assert_eq!(with_source.len(), 3, "text header + PNG image + SVG source text: {with_source:?}");
        assert_eq!(with_source[1]["type"], "image");
        assert_eq!(with_source[1]["mimeType"], "image/png");
        assert_eq!(with_source[2]["type"], "text");
        assert!(with_source[2]["text"].as_str().unwrap().contains("<rect"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_missing_and_over_limit_batches() {
        assert!(encode_image_bytes(b"not an image", ReadImageOptions::default()).is_err());

        let missing = ImageTarget { short_id: "3f9a1c".into(), caption: "Missing".into(), path: None };
        let err = build_read_image_blocks(&[missing], ReadImageOptions::default()).unwrap_err();
        assert!(err.contains("id:3f9a1c") && err.contains("missing"), "{err}");

        let too_many: Vec<_> =
            (0..=MAX_IMAGES_PER_CALL).map(|i| ImageTarget { short_id: format!("000{i}"), caption: String::new(), path: None }).collect();
        assert!(build_read_image_blocks(&too_many, ReadImageOptions::default()).unwrap_err().contains("too many images"));

        let dir = std::env::temp_dir().join(format!("flowie-mcp-img-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("a.png");
        let noisy = make_noisy_png(128, 128);
        std::fs::write(&p, &noisy).unwrap();
        let targets = vec![
            ImageTarget { short_id: "aaaa".into(), caption: "One".into(), path: Some(p.clone()) },
            ImageTarget { short_id: "bbbb".into(), caption: "Two".into(), path: Some(p.clone()) },
        ];
        let err = build_read_image_blocks_with_caps(
            &targets,
            ReadImageOptions { max_edge: 128, include_source: false },
            noisy.len() + 1024,
            noisy.len() + 1024,
        )
        .unwrap_err();
        assert!(err.contains("combined image payload"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
