// - Embed every SVG in assets/icons (Lucide, ISC license) as `icons/<name>.svg`.
// - Embed every locales/<code>.json (English first: the source and fallback).
use std::fmt::Write;
use std::path::PathBuf;

fn main() {
    // A shared target can reuse both this executable and its generated tables across checkouts.
    // Enumerate this invocation's files; resolve the contents when the UI crate is compiled.
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed=assets/icons");
    let mut names: Vec<String> = std::fs::read_dir(root.join("assets/icons"))
        .expect("assets/icons")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    let mut src = String::from("pub static ICONS: &[(&str, &[u8])] = &[\n");
    for n in &names {
        let key = format!("icons/{n}");
        writeln!(src, r#"    ({key:?}, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", {key:?}))),"#).unwrap();
    }
    src.push_str("];\n");
    std::fs::write(out.join("icons.rs"), src).unwrap();

    println!("cargo:rerun-if-changed=locales");
    let mut codes: Vec<String> = std::fs::read_dir(root.join("locales"))
        .expect("locales")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
        .collect();
    codes.sort_by_key(|c| (c != "en", c.clone()));
    assert_eq!(codes.first().map(String::as_str), Some("en"), "locales/en.json is required");
    let mut src = String::from("pub static LOCALES: &[(&str, &str)] = &[\n");
    for c in &codes {
        writeln!(src, r#"    ({c:?}, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/", {c:?}, ".json"))),"#).unwrap();
    }
    src.push_str("];\n");
    std::fs::write(out.join("locales.rs"), src).unwrap();
}
