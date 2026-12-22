//! Bounded native image reads inside a user-selected directory.
//! Hosts open their platform-specific permission scope before calling.
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn read_file_in(folder: &Path, path: &str, max: usize) -> Result<Vec<u8>, String> {
    // A denied read means the grant is gone (the bookmark went stale, or the folder moved or
    // lost its permissions), not that the agent asked for the wrong file: say how to fix it.
    let lost = || {
        format!(
            "Flowie can no longer read the image folder {}. The user can choose it again in Flowie → Settings → Agent → Image folder.",
            folder.display()
        )
    };
    let io = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied { lost() } else { format!("{path}: {e}") };
    let root = folder.canonicalize().map_err(|_| lost())?;
    let wanted = Path::new(path);
    let wanted: PathBuf = if wanted.is_absolute() { wanted.into() } else { root.join(wanted) };
    let file = wanted.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => lost(),
        _ => format!("there is no file at {path}"),
    })?;
    if !file.starts_with(&root) {
        return Err(format!("{path} is outside {}", root.display()));
    }
    let meta = std::fs::metadata(&file).map_err(io)?;
    if !meta.is_file() {
        return Err(format!("{path} is not a file"));
    }
    let too_large = || format!("{path} is larger than {} MB", max >> 20);
    if meta.len() > max as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(&file).and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes)).map_err(io)?;
    if bytes.len() > max {
        return Err(too_large());
    }
    Ok(bytes)
}
