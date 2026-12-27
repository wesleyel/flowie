//! Release artifact verification and `SHA256SUMS.txt` generation/parsing.

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

const RELEASE_SUFFIXES: &[&str] =
    &["macos-arm64.dmg", "macos-x64.dmg", "windows-x64-setup.exe", "windows-x64.zip", "linux-x86_64.tar.gz", "linux-x86_64.AppImage"];

/// Verifies all expected desktop release assets in `dir` for `version` and writes `SHA256SUMS.txt`.
pub fn generate_release_sums(dir: &Path, version: &str) -> Result<()> {
    let mut lines = Vec::with_capacity(RELEASE_SUFFIXES.len());
    for suffix in RELEASE_SUFFIXES {
        let filename = format!("Flowie-{version}-{suffix}");
        let path = dir.join(&filename);
        let meta = fs::metadata(&path).with_context(|| format!("missing release asset {}", path.display()))?;
        if !meta.is_file() || meta.len() == 0 {
            bail!("release asset {} is empty or not a regular file", path.display());
        }
        let digest = sha256_file(&path)?;
        lines.push(format!("{digest}  {filename}"));
    }

    let out_path = dir.join("SHA256SUMS.txt");
    let content = format!("{}\n", lines.join("\n"));
    fs::write(&out_path, content).with_context(|| format!("writing {}", out_path.display()))?;
    Ok(())
}

/// Computes the lowercase hex SHA-256 digest of a file.
pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).with_context(|| format!("reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Extracts the lowercase 64-hex SHA-256 digest for `filename` from `SHA256SUMS.txt` content.
pub fn find_sha256_in_sums(sums_content: &str, filename: &str) -> Option<String> {
    for line in sums_content.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(target) = parts.next() else {
            continue;
        };
        let normalized_target = target.strip_prefix('*').unwrap_or(target);
        if normalized_target == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_parses_sha256sums() {
        let dir = std::env::temp_dir().join(format!("flowie-xtask-sums-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let version = "1.2.4";
        for suffix in RELEASE_SUFFIXES {
            fs::write(dir.join(format!("Flowie-{version}-{suffix}")), suffix.as_bytes()).unwrap();
        }
        generate_release_sums(&dir, version).unwrap();

        let sums = fs::read_to_string(dir.join("SHA256SUMS.txt")).unwrap();
        let arm_hash = find_sha256_in_sums(&sums, "Flowie-1.2.4-macos-arm64.dmg").unwrap();
        assert_eq!(arm_hash.len(), 64);
        assert!(find_sha256_in_sums(&sums, "Flowie-1.2.4-windows-x64.zip").is_some());
        assert!(find_sha256_in_sums(
            "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789 *Flowie-1.2.4-macos-x64.dmg\n",
            "Flowie-1.2.4-macos-x64.dmg"
        )
        .is_some_and(|h| h.starts_with("abcdef")));

        let _ = fs::remove_dir_all(&dir);
    }
}
