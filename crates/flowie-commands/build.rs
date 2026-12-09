// flowie-cloudkit's Swift code needs the Swift runtime, which macOS keeps in /usr/lib/swift.
// A dependency's link arguments don't reach this crate's test binaries, so the search path is
// set here (as in flowie-app's build.rs).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
}
