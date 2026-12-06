//! Image files. Each bullet holds at most one image (`BlockKind::Image`,
//! the text is its caption). Files live beside the database in
//! `<database>.images/<ab>/<sha256>.<ext>`, named by their content, so each is written
//! once (temp file, fsync, rename) before any bullet refers to it, backups
//! copy it once, and identical images are stored once. The database keeps
//! each file's type and size (`blobs`), so a row's height is known without
//! decoding the image.
//!
//! The folder itself (`ImageDir`) needs a file system and comes with the `store` feature;
//! naming and sniffing images don't.

#[cfg(feature = "store")]
use std::collections::HashSet;
#[cfg(feature = "store")]
use std::io::Write;
#[cfg(feature = "store")]
use std::path::{Path, PathBuf};
#[cfg(feature = "store")]
use std::sync::Mutex;
#[cfg(feature = "store")]
use std::time::SystemTime;

use sha2::{Digest, Sha256};

/// Coordinates in-process `put` and `collect` metadata/unlink steps so launch
/// garbage collection can never delete an image file that is being reused or
/// written concurrently.
#[cfg(feature = "store")]
static FILE_OP_LOCK: Mutex<()> = Mutex::new(());

/// Largest image accepted.
pub const MAX_BYTES: usize = 50 << 20;

/// What the database knows about one image file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobInfo {
    /// `<sha256>.<ext>`.
    pub name: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    /// Not PNG, JPEG, GIF, WebP or SVG.
    Unsupported,
    TooLarge,
    Io(String),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::Unsupported => write!(f, "not a PNG, JPEG, GIF, WebP or SVG image"),
            ImageError::TooLarge => write!(f, "image larger than {} MB", MAX_BYTES >> 20),
            ImageError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// The file types Flowie keeps: (extension, MIME type).
const TYPES: [(&str, &str); 5] =
    [("png", "image/png"), ("jpg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("svg", "image/svg+xml")];

/// Whether `name` is an image file name as stored: 64 hex digits and a known extension.
pub fn is_name(name: &str) -> bool {
    let Some((hash, ext)) = name.split_once('.') else { return false };
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && TYPES.iter().any(|(e, _)| *e == ext)
}

/// The MIME type of a stored name's extension.
pub fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("");
    TYPES.iter().find(|(e, _)| *e == ext).map_or("application/octet-stream", |(_, m)| m)
}

/// The type and pixel size of an image, read from its header.
pub fn sniff(b: &[u8]) -> Option<(&'static str, &'static str, u32, u32)> {
    let (ext, w, h) = if let Some((ext, w, h)) = raster_size(b) {
        (ext, w, h)
    } else if let Some((w, h)) = svg_size(b) {
        ("svg", w, h)
    } else {
        return None;
    };
    let mime = TYPES.iter().find(|(e, _)| *e == ext)?.1;
    (w > 0 && h > 0).then_some((ext, mime, w, h))
}

fn raster_size(b: &[u8]) -> Option<(&'static str, u32, u32)> {
    // `imagesize` reads a 12-byte prefix to detect the container, whereas minimal
    // 10-byte GIF headers (6-byte signature + 4-byte screen size) appear in tests.
    let mut padded = [0u8; 12];
    let slice = if b.len() >= 10 && b.len() < 12 && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        padded[..b.len()].copy_from_slice(b);
        &padded[..]
    } else {
        b
    };
    let mut cursor = std::io::Cursor::new(slice);
    let kind = imagesize::reader_type(&mut cursor).ok()?;
    let ext = match kind {
        imagesize::ImageType::Png => "png",
        imagesize::ImageType::Jpeg => "jpg",
        imagesize::ImageType::Gif => "gif",
        imagesize::ImageType::Webp => "webp",
        _ => return None,
    };
    let size = kind.reader_size(&mut cursor).ok()?;
    Some((ext, u32::try_from(size.width).ok()?, u32::try_from(size.height).ok()?))
}

fn is_xml_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

fn trim_xml_ws(s: &str) -> &str {
    s.trim_start_matches([' ', '\t', '\r', '\n'])
}

/// Consume one SVG `<number>` prefix (`[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?`).
fn take_svg_number(s: &str) -> Option<(f64, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let has_int = i > int_start;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if !has_int && i == frac_start {
            return None;
        }
    } else if !has_int {
        return None;
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut exp = i + 1;
        if exp < bytes.len() && matches!(bytes[exp], b'+' | b'-') {
            exp += 1;
        }
        let digits = exp;
        while exp < bytes.len() && bytes[exp].is_ascii_digit() {
            exp += 1;
        }
        if exp > digits {
            i = exp;
        }
    }
    let n: f64 = s[..i].parse().ok()?;
    n.is_finite().then_some((n, &s[i..]))
}

fn parse_svg_length(s: &str) -> Option<(f64, bool)> {
    let s = trim_xml_ws(s).trim_end_matches([' ', '\t', '\r', '\n']);
    let (n, unit) = take_svg_number(s)?;
    if n < 0.0 {
        return None;
    }
    if unit == "%" {
        return Some((n, true));
    }
    let px = if unit.is_empty() || unit.eq_ignore_ascii_case("px") {
        n
    } else if unit.eq_ignore_ascii_case("pt") {
        n * 96.0 / 72.0
    } else if unit.eq_ignore_ascii_case("pc") {
        n * 16.0
    } else if unit.eq_ignore_ascii_case("in") {
        n * 96.0
    } else if unit.eq_ignore_ascii_case("cm") {
        n * 96.0 / 2.54
    } else if unit.eq_ignore_ascii_case("mm") {
        n * 96.0 / 25.4
    } else if unit.eq_ignore_ascii_case("em") {
        n * 16.0
    } else if unit.eq_ignore_ascii_case("ex") {
        n * 8.0
    } else {
        return None;
    };
    px.is_finite().then_some((px, false))
}

fn parse_svg_view_box(s: &str) -> Option<(f64, f64)> {
    let mut rest = trim_xml_ws(s);
    let mut nums = [0.0; 4];
    for (idx, slot) in nums.iter_mut().enumerate() {
        if idx > 0 {
            let before = rest.len();
            rest = trim_xml_ws(rest);
            let had_ws = rest.len() < before;
            if let Some(after_comma) = rest.strip_prefix(',') {
                rest = trim_xml_ws(after_comma);
            } else if !had_ws && !rest.starts_with(['+', '-']) {
                return None;
            }
        }
        let (n, next) = take_svg_number(rest)?;
        *slot = n;
        rest = next;
    }
    if !trim_xml_ws(rest).is_empty() {
        return None;
    }
    let (vb_w, vb_h) = (nums[2], nums[3]);
    (vb_w > 0.0 && vb_h > 0.0).then_some((vb_w, vb_h))
}

/// Skip XML declarations, processing instructions, comments and `<!DOCTYPE ...>` before the root tag.
fn skip_xml_prolog(mut s: &str) -> Option<&str> {
    loop {
        s = trim_xml_ws(s);
        if let Some(rest) = s.strip_prefix("<?") {
            let end = rest.find("?>")?;
            s = &rest[end + 2..];
        } else if let Some(rest) = s.strip_prefix("<!--") {
            let end = rest.find("-->")?;
            if rest[..end].contains("--") {
                return None;
            }
            s = &rest[end + 3..];
        } else if let Some(rest) = s.strip_prefix("<!DOCTYPE") {
            if !rest.as_bytes().first().is_some_and(|b| is_xml_ws(*b)) {
                return None;
            }
            s = skip_doctype(rest)?;
        } else {
            return Some(s);
        }
    }
}

fn skip_doctype(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut bracket_depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
                i += 1;
            }
            b'<' if bracket_depth > 0 && s[i..].starts_with("<!--") => {
                let end = s[i + 4..].find("-->")?;
                i += 4 + end + 3;
            }
            b'<' if bracket_depth > 0 && s[i..].starts_with("<?") => {
                let end = s[i + 2..].find("?>")?;
                i += 2 + end + 2;
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' if bracket_depth > 0 => {
                bracket_depth -= 1;
                i += 1;
            }
            b'>' if bracket_depth == 0 => return Some(&s[i + 1..]),
            _ => i += 1,
        }
    }
    None
}

fn is_xml_name_char(c: char, start: bool) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic() || matches!(c, '_' | ':') || (!start && (c.is_ascii_digit() || matches!(c, '-' | '.')))
    } else {
        !c.is_whitespace() && !matches!(c, '<' | '>' | '/' | '=' | '"' | '\'')
    }
}

fn take_xml_name(s: &str) -> Option<(&str, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    if !is_xml_name_char(first, true) {
        return None;
    }
    let end = chars.find(|&(_, c)| !is_xml_name_char(c, false)).map_or(s.len(), |(idx, _)| idx);
    Some((&s[..end], &s[end..]))
}

fn unescape_xml_attr(raw: &str) -> Option<std::borrow::Cow<'_, str>> {
    if !raw.contains('&') {
        return Some(std::borrow::Cow::Borrowed(raw));
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';')?;
        let entity = &after[..semi];
        let ch = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)?
            }
            _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32)?,
            _ => return None,
        };
        out.push(ch);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Some(std::borrow::Cow::Owned(out))
}

#[derive(Default)]
struct SvgRootAttrs {
    width: Option<(f64, bool)>,
    height: Option<(f64, bool)>,
    view_box: Option<(f64, f64)>,
}

/// Scan only the root `<svg ...>` opening tag and extract its sizing attributes.
fn scan_svg_root(text: &str) -> Option<SvgRootAttrs> {
    let rest = skip_xml_prolog(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    let rest = rest.strip_prefix('<')?;
    let (qname, mut rest) = take_xml_name(rest)?;
    let (prefix, local) = match qname.split_once(':') {
        Some((p, l)) if !p.is_empty() && !l.contains(':') => (Some(p), l),
        None => (None, qname),
        Some(_) => return None,
    };
    if local != "svg" {
        return None;
    }

    let xmlns_attr = prefix.map(|p| format!("xmlns:{p}"));
    let mut ns_matched = prefix.is_none();
    let mut seen_attrs: Vec<&str> = Vec::new();
    let mut attrs = SvgRootAttrs::default();

    loop {
        let before = rest.len();
        rest = trim_xml_ws(rest);
        let had_ws = rest.len() < before;
        if let Some(after) = rest.strip_prefix("/>") {
            if skip_xml_prolog(after)?.is_empty() {
                break;
            }
            return None;
        }
        if let Some(after) = rest.strip_prefix('>') {
            let close_tag = format!("</{qname}");
            let close_pos = after.rfind(&close_tag)?;
            let tail = trim_xml_ws(&after[close_pos + close_tag.len()..]).strip_prefix('>')?;
            if !skip_xml_prolog(tail)?.is_empty() {
                return None;
            }
            break;
        }
        if !had_ws {
            return None;
        }
        let (attr_name, next) = take_xml_name(rest)?;
        if seen_attrs.contains(&attr_name) {
            return None;
        }
        seen_attrs.push(attr_name);
        rest = trim_xml_ws(next).strip_prefix('=')?;
        rest = trim_xml_ws(rest);
        let quote = *rest.as_bytes().first().filter(|&&b| b == b'"' || b == b'\'')? as char;
        rest = &rest[1..];
        let end_quote = rest.find(quote)?;
        let raw_val = &rest[..end_quote];
        if raw_val.contains('<') {
            return None;
        }
        rest = &rest[end_quote + 1..];

        match attr_name {
            "xmlns" if prefix.is_none() => {
                let val = unescape_xml_attr(raw_val)?;
                if val.as_ref() != "http://www.w3.org/2000/svg" {
                    return None;
                }
            }
            name if xmlns_attr.as_deref() == Some(name) => {
                let val = unescape_xml_attr(raw_val)?;
                if val.as_ref() != "http://www.w3.org/2000/svg" {
                    return None;
                }
                ns_matched = true;
            }
            "width" => {
                let val = unescape_xml_attr(raw_val)?;
                attrs.width = parse_svg_length(&val);
            }
            "height" => {
                let val = unescape_xml_attr(raw_val)?;
                attrs.height = parse_svg_length(&val);
            }
            "viewBox" => {
                let val = unescape_xml_attr(raw_val)?;
                attrs.view_box = parse_svg_view_box(&val);
            }
            _ => {}
        }
    }

    ns_matched.then_some(attrs)
}

/// Sniff an SVG document and return its logical size in CSS pixels.
fn svg_size(b: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(b).ok()?;
    let SvgRootAttrs { width, height, view_box } = scan_svg_root(text)?;
    let (w, h) = match (width, height, view_box) {
        (Some((w, false)), Some((h, false)), _) => (w, h),
        (_, _, Some((vb_w, vb_h))) => {
            let w = match width {
                Some((v, false)) => v,
                Some((pct, true)) => vb_w * pct / 100.0,
                None => match height {
                    Some((h, false)) => h * (vb_w / vb_h),
                    _ => vb_w,
                },
            };
            let h = match height {
                Some((v, false)) => v,
                Some((pct, true)) => vb_h * pct / 100.0,
                None => match width {
                    Some((w, false)) => w * (vb_h / vb_w),
                    _ => vb_h,
                },
            };
            (w, h)
        }
        _ => (
            match width {
                Some((v, false)) => v,
                Some((pct, true)) => pct,
                None => 100.0,
            },
            match height {
                Some((v, false)) => v,
                Some((pct, true)) => pct,
                None => 100.0,
            },
        ),
    };
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some((w.round().max(1.0).min(u32::MAX as f64) as u32, h.round().max(1.0).min(u32::MAX as f64) as u32))
}

/// What storing `bytes` would record, without writing anything.
pub fn info(bytes: &[u8]) -> Result<BlobInfo, ImageError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImageError::TooLarge);
    }
    let (ext, mime, width, height) = sniff(bytes).ok_or(ImageError::Unsupported)?;
    let hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    Ok(BlobInfo { name: format!("{hash}.{ext}"), mime: mime.into(), width, height, size: bytes.len() as u64 })
}

/// The folder of image files beside a database.
#[cfg(feature = "store")]
#[derive(Debug, Clone)]
pub struct ImageDir {
    root: PathBuf,
}

#[cfg(feature = "store")]
impl ImageDir {
    pub fn new(root: PathBuf) -> ImageDir {
        ImageDir { root }
    }

    /// A private image folder for this database, including its full filename.
    pub fn beside(db: &Path) -> ImageDir {
        let mut path = db.as_os_str().to_owned();
        path.push(".images");
        ImageDir::new(path.into())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the file `name` lives (`None` for a name that isn't one).
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        is_name(name).then(|| self.root.join(&name[..2]).join(name))
    }

    pub fn has(&self, name: &str) -> bool {
        self.path(name).is_some_and(|p| p.is_file())
    }

    pub fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        let path = self.path(name).ok_or_else(|| std::io::Error::other("not an image name"))?;
        std::fs::read(path)
    }

    /// Store an image (once: the same bytes give the same file).
    /// Reusing an existing file refreshes its modification time so concurrent
    /// garbage collection does not treat it as an old unused file.
    pub fn put(&self, bytes: &[u8]) -> Result<BlobInfo, ImageError> {
        let info = info(bytes)?;
        let path = self.path(&info.name).expect("a stored name");
        let io = |e: std::io::Error| ImageError::Io(e.to_string());
        let dir = path.parent().expect("inside the image folder");
        let (tmp, mut file) = {
            let _guard = FILE_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(existing) = std::fs::OpenOptions::new().write(true).open(&path) {
                if existing.set_modified(SystemTime::now()).is_ok() {
                    return Ok(info);
                }
            }
            std::fs::create_dir_all(dir).map_err(io)?;
            loop {
                let tmp = dir.join(format!(".{}.tmp-{}", info.name, uuid::Uuid::new_v4().simple()));
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
                    Ok(file) => break (tmp, file),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(io(error)),
                }
            }
        };
        let written = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            #[cfg_attr(target_family = "wasm", allow(clippy::drop_non_drop))]
            drop(file);
            let _guard = FILE_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            match std::fs::rename(&tmp, &path) {
                Ok(()) => Ok(()),
                Err(error) => std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .and_then(|existing| existing.set_modified(SystemTime::now()))
                    .map_err(|_| error),
            }
        })();
        let _ = std::fs::remove_file(&tmp);
        written.map_err(io)?;
        Ok(info)
    }

    /// Delete image files not in `keep` and older than `min_age` (younger
    /// ones may have just been added); returns the names removed.
    pub fn collect(&self, keep: &HashSet<String>, min_age: std::time::Duration) -> Vec<String> {
        let mut removed = Vec::new();
        let Ok(dirs) = std::fs::read_dir(&self.root) else { return removed };
        for dir in dirs.flatten() {
            if !dir.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let path = f.path();
                let _guard = FILE_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                // Leftover temp files too, but only old ones: one may be in the middle of a write.
                let age =
                    std::fs::symlink_metadata(&path).and_then(|metadata| metadata.modified()).ok().and_then(|time| time.elapsed().ok());
                let Some(age) = age else { continue };
                let stale_tmp = name.starts_with('.') && age.as_secs() > 3600;
                let unused = is_name(&name) && !keep.contains(&name) && age >= min_age;
                if (unused || stale_tmp) && std::fs::remove_file(&path).is_ok() && unused {
                    removed.push(name);
                }
            }
            let _guard = FILE_OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _ = std::fs::remove_dir(dir.path()); // only if now empty
        }
        removed
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 3×2 PNG.
    pub fn png() -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        b.extend(3u32.to_be_bytes());
        b.extend(2u32.to_be_bytes());
        b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn sniffs_sizes() {
        assert_eq!(sniff(&png()), Some(("png", "image/png", 3, 2)));
        let gif = b"GIF89a\x05\x00\x07\x00rest";
        assert_eq!(sniff(gif), Some(("gif", "image/gif", 5, 7)));
        // SOI, an APP0 segment, then SOF0 with height 10, width 20.
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 10, 0, 20, 3, 0, 0, 0];
        assert_eq!(sniff(&jpeg), Some(("jpg", "image/jpeg", 20, 10)));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0\0\0\0\0".to_vec();
        webp.extend([99, 0, 0, 49, 0, 0]);
        assert_eq!(sniff(&webp), Some(("webp", "image/webp", 100, 50)));
        assert_eq!(sniff(b"hello"), None);
        assert_eq!(info(b"<html/>"), Err(ImageError::Unsupported));
        assert_eq!(info(b"<svg width=\"0\" height=\"10\"/>"), Err(ImageError::Unsupported));
        assert_eq!(info(b"<svg"), Err(ImageError::Unsupported));
        assert_eq!(sniff(b"<svg/>"), Some(("svg", "image/svg+xml", 100, 100)));
        assert_eq!(
            sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"120\"/>"),
            Some(("svg", "image/svg+xml", 240, 120))
        );
        assert_eq!(
            sniff(b"<?xml version=\"1.0\"?><svg viewBox=\"0 0 320 180\" width=\"100%\" height=\"100%\"/>"),
            Some(("svg", "image/svg+xml", 320, 180))
        );
        assert_eq!(sniff(b"<svg viewBox=\"0, 0, 200, 100\" width=\"400px\"/>"), Some(("svg", "image/svg+xml", 400, 200)));
        assert_eq!(sniff(b"<svg width=\"72pt\" height=\"1in\"/>"), Some(("svg", "image/svg+xml", 96, 96)));
        assert_eq!(
            sniff(
                b"\xef\xbb\xbf<?xml version=\"1.0\"?><!-- header --><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [<!ENTITY foo \"bar\">]>\n<svg:svg xmlns:svg='http://www.w3.org/2000/svg' viewBox='-10 -20 150.5 80.25'><g><rect width='10' height='10'/></g></svg:svg><!-- tail -->"
            ),
            Some(("svg", "image/svg+xml", 151, 80))
        );
        assert_eq!(sniff(b"<svg width='2.54cm' height='25.4mm'></svg>"), Some(("svg", "image/svg+xml", 96, 96)));
        assert_eq!(sniff(b"<svg width='2em' height='4ex' viewBox='0 0 10 10'/>"), Some(("svg", "image/svg+xml", 32, 32)));
        assert_eq!(sniff(b"<svg xmlns='http://www.w3.org/1999/xhtml' width='50' height='50'/>"), None);
        assert_eq!(sniff(b"<svg:svg width='50' height='50'/>"), None);
        assert_eq!(sniff(b"<svg width='50' height='50'>"), None);
        assert_eq!(sniff(b"<svg width='50' width='60' height='50'/>"), None);
    }

    #[cfg(feature = "store")]
    #[test]
    fn collecting_one_database_leaves_its_neighbours_images_alone() {
        let dir = std::env::temp_dir().join(format!("flowie-images-{}", crate::NodeId::random()));
        let first = ImageDir::beside(&dir.join("notes.sqlite"));
        let second = ImageDir::beside(&dir.join("notes.db"));
        let image = first.put(&png()).unwrap();
        second.put(&png()).unwrap();
        assert_eq!(first.collect(&HashSet::new(), std::time::Duration::ZERO), std::slice::from_ref(&image.name));
        assert_eq!(second.read(&image.name).unwrap(), png());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(feature = "store")]
    #[test]
    fn stores_once_and_collects_unused() {
        let dir = std::env::temp_dir().join(format!("flowie-images-{}", crate::tree::NodeId::random()));
        let images = ImageDir::new(dir.clone());
        let a = images.put(&png()).unwrap();
        assert!(is_name(&a.name) && a.name.ends_with(".png"));
        assert_eq!((a.width, a.height, a.size), (3, 2, png().len() as u64));
        assert_eq!(images.put(&png()).unwrap(), a);
        assert_eq!(images.read(&a.name).unwrap(), png());
        assert_eq!(images.path("../etc/passwd"), None);
        let mut other = png();
        other.push(0);
        let b = images.put(&other).unwrap();
        assert_eq!(images.collect(&[a.name.clone()].into_iter().collect(), std::time::Duration::ZERO), std::slice::from_ref(&b.name));
        assert!(images.has(&a.name) && !images.has(&b.name));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(feature = "store")]
    #[test]
    fn reusing_an_old_image_refreshes_mtime_so_collection_keeps_it() {
        let dir = std::env::temp_dir().join(format!("flowie-images-reuse-{}", crate::tree::NodeId::random()));
        let images = ImageDir::new(dir.clone());
        let a = images.put(&png()).unwrap();
        let path = images.path(&a.name).unwrap();
        // Backdate the file so an unused-image sweep would normally delete it.
        let old = SystemTime::now() - std::time::Duration::from_secs(7200);
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(old).unwrap();

        // Re-pasting the same image reuses the file and refreshes its mtime.
        assert_eq!(images.put(&png()).unwrap(), a);
        assert!(images.collect(&HashSet::new(), std::time::Duration::from_secs(3600)).is_empty());
        assert!(images.has(&a.name));
        assert_eq!(images.read(&a.name).unwrap(), png());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
