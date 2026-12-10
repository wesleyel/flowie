//! Share package dialogs. The format lives in `flowie_core::package`.

pub mod export;
pub mod import;

pub use export::PackageExportModal;
pub use import::{is_package, path_from_url, PackageImportModal};

use flowie_ui::i18n::t;

/// "12 KB", "1.4 MB".
pub fn size_label(bytes: usize) -> String {
    let kb = bytes.div_ceil(1024).max(1);
    if kb < 1024 {
        t!("package.size_kb", n = kb)
    } else {
        t!("package.size_mb", n = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0)))
    }
}
