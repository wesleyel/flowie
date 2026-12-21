// Share the original Lucide assets without linking GPUI into this renderer.
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from("../flowie-ui/assets/icons");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|path| path.extension().is_some_and(|ext| ext == "svg")).collect();
    files.sort();
    let mut data = String::from("fn glyph(name: &str) -> &'static rune::Icon {\n match name {\n");
    for file in files {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let svg = fs::read_to_string(&file).unwrap();
        let clean = svg[svg.find("<svg").unwrap()..].replace("stroke-width=\"2\"", "stroke-width=\"1.65\"");
        writeln!(data, "{name:?} => &rune::Icon{{name:{name:?}, view:24.0, body:{clean:?}}},").unwrap();
    }
    let more = r#"<svg viewBox="0 0 24 24" fill="currentColor"><circle cx="4" cy="12" r="1.7"/><circle cx="12" cy="12" r="1.7"/><circle cx="20" cy="12" r="1.7"/></svg>"#;
    writeln!(data, "\"more\" => &rune::Icon{{name:\"more\", view:24.0, body:{more:?}}},").unwrap();
    data.push_str("_ => glyph(\"circle\"),\n}\n}\n");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icons.rs"), data).unwrap();

    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/AppIcon.ico");
        winresource::WindowsResource::new()
            .set_icon("../../assets/AppIcon.ico")
            .set("ProductName", "Flowie")
            .set("FileDescription", "Flowie • Rune")
            .compile()
            .expect("embed Flowie icon");
    }
}
