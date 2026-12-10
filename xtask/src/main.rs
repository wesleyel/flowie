//! Flowie repository automation CLI (`cargo xtask <command>`).

use std::path::PathBuf;

use anyhow::{bail, Result};
use xtask::{checksum, crates_release, formats, notes, package, smoke, tap_update, web};

const HELP_ROOT: &str = "\
Flowie engineering and release automation

Usage: cargo xtask <command> [options]

Commands:
  check-notes    Validate or render bilingual release notes from CHANGELOG*.md
  check-formats  Check SQLite format snapshots, SemVer freezes, and SQL writes
  smoke-mcp      Smoke-test a built `flowie` binary over MCP stdio JSON-RPC
  package        Package, optionally smoke-test, and output a desktop archive
  bundle-macos   Wrap a macOS binary into a minimal `.app` bundle
  sign-macos     Sign and notarize a macOS `.app` bundle into `.dmg` or `.zip`
  bundle-linux   Package a Linux binary into `.tar.gz` and `.AppImage`
  checksum       Verify desktop release assets and generate `SHA256SUMS.txt`
  tap-update     Update a Homebrew cask in `$FLOWIE_TAP_REPO` from `SHA256SUMS.txt`
  crate          Verify, bump, tag, and publish standalone crates.io crates
  web            Install prebuilt wasm tools, run `flowie-wasm` tests, and build `web/dist`
";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help(String),
    CheckNotes { print_version: bool, check: bool, github: bool, version: Option<String> },
    CheckFormats { version: Option<String> },
    SmokeMcp { binary: PathBuf },
    Package { platform: package::Platform, smoke_test: bool, binary: PathBuf, outdir: Option<PathBuf> },
    BundleMacos { binary: PathBuf, app_name: String, bundle_id: String, outdir: Option<PathBuf> },
    SignMacos { app: PathBuf, output: PathBuf },
    BundleLinux { binary: PathBuf, outdir: Option<PathBuf> },
    Checksum { version: String, dir: PathBuf },
    TapUpdate { version: String, sums_file: PathBuf, cask: String },
    Crate(crates_release::CrateCommand),
    WebTools(Vec<web::WebTool>),
    WebCheck,
    WebBuild,
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = parse_args(&args)?;
    let root = xtask::repo_root();
    match command {
        Command::Help(text) => {
            print!("{text}");
            Ok(())
        }
        Command::CheckNotes { print_version, check, github, version } => {
            let mode = if print_version {
                notes::NotesMode::PrintVersion
            } else if check {
                notes::NotesMode::Check
            } else if let Some(version) = version {
                notes::NotesMode::Render { version, github }
            } else {
                bail!("expected --print-version, --check, or a release version (e.g. 1.2.3)");
            };
            notes::run(&root, mode)
        }
        Command::CheckFormats { version } => formats::run(&root, version.as_deref()),
        Command::SmokeMcp { binary } => smoke::run(&binary),
        Command::Package { platform, smoke_test, binary, outdir } => {
            package::run_package(&root, platform, &binary, outdir.as_deref(), smoke_test)
        }
        Command::BundleMacos { binary, app_name, bundle_id, outdir } => {
            package::run_bundle_macos(&root, &binary, &app_name, &bundle_id, outdir.as_deref())
        }
        Command::SignMacos { app, output } => package::run_sign_macos(&app, &output),
        Command::BundleLinux { binary, outdir } => package::run_bundle_linux(&root, &binary, outdir.as_deref()),
        Command::Checksum { version, dir } => checksum::generate_release_sums(&dir, &version),
        Command::TapUpdate { version, sums_file, cask } => tap_update::run(&version, &sums_file, &cask),
        Command::Crate(cmd) => crates_release::run(&root, cmd),
        Command::WebTools(tools) => web::ensure_tools(&root, &tools),
        Command::WebCheck => web::run_check(&root),
        Command::WebBuild => web::run_build(&root),
    }
}

fn parse_args(args: &[String]) -> Result<Command> {
    let Some((sub, rest)) = args.split_first() else {
        return Ok(Command::Help(HELP_ROOT.to_owned()));
    };
    if matches!(sub.as_str(), "-h" | "--help" | "help") {
        return Ok(Command::Help(HELP_ROOT.to_owned()));
    }
    match sub.as_str() {
        "check-notes" => parse_check_notes(rest),
        "check-formats" => parse_check_formats(rest),
        "smoke-mcp" => parse_smoke_mcp(rest),
        "package" => parse_package(rest),
        "bundle-macos" => parse_bundle_macos(rest),
        "sign-macos" => parse_sign_macos(rest),
        "bundle-linux" => parse_bundle_linux(rest),
        "checksum" => parse_checksum(rest),
        "tap-update" => parse_tap_update(rest),
        "crate" => parse_crate(rest),
        "web" => parse_web(rest),
        other => bail!("unknown xtask command '{other}'; run `cargo xtask --help`"),
    }
}

fn wants_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "-h" || a == "--help")
}

fn next_flag_value<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str> {
    *idx += 1;
    args.get(*idx).map(String::as_str).ok_or_else(|| anyhow::anyhow!("missing value for {flag}"))
}

fn collect_positionals<'a>(
    args: &'a [String],
    mut on_flag: impl FnMut(&str, &'a [String], &mut usize) -> Result<bool>,
) -> Result<Vec<&'a str>> {
    let mut positionals = Vec::new();
    let mut after_dashdash = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if !after_dashdash && arg == "--" {
            after_dashdash = true;
            i += 1;
            continue;
        }
        if !after_dashdash && arg.starts_with('-') {
            if !on_flag(arg, args, &mut i)? {
                bail!("unknown option '{arg}'");
            }
            i += 1;
            continue;
        }
        positionals.push(arg);
        i += 1;
    }
    Ok(positionals)
}

fn parse_check_notes(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask check-notes [--print-version | --check | <version> [--github]]\n".to_owned()));
    }
    let mut print_version = false;
    let mut check = false;
    let mut github = false;
    let pos = collect_positionals(args, |flag, _, _| {
        match flag {
            "--print-version" => print_version = true,
            "--check" => check = true,
            "--github" => github = true,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    if pos.len() > 1 {
        bail!("check-notes accepts at most one <version> argument");
    }
    let version = pos.first().map(|s| (*s).to_owned());
    if print_version && (check || github || version.is_some()) {
        bail!("--print-version cannot be combined with --check, --github, or <version>");
    }
    if check && (github || version.is_some()) {
        bail!("--check cannot be combined with --github or <version>");
    }
    Ok(Command::CheckNotes { print_version, check, github, version })
}

fn parse_check_formats(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask check-formats [version]\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if pos.len() > 1 {
        bail!("check-formats accepts at most one [version] argument");
    }
    Ok(Command::CheckFormats { version: pos.first().map(|s| (*s).to_owned()) })
}

fn parse_smoke_mcp(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask smoke-mcp <binary>\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if pos.len() != 1 {
        bail!("Usage: cargo xtask smoke-mcp <binary>");
    }
    Ok(Command::SmokeMcp { binary: PathBuf::from(pos[0]) })
}

fn parse_package(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help(
            "Usage: cargo xtask package --platform <macos-arm64|macos-x64|windows-x64|linux-x64> [--smoke-test] <binary> [outdir]\n"
                .to_owned(),
        ));
    }
    let mut platform: Option<package::Platform> = None;
    let mut smoke_test = false;
    let pos = collect_positionals(args, |flag, all, idx| {
        if let Some(val) = flag.strip_prefix("--platform=") {
            platform = Some(package::Platform::parse(val)?);
            return Ok(true);
        }
        match flag {
            "--platform" => {
                let val = next_flag_value(all, idx, "--platform")?;
                platform = Some(package::Platform::parse(val)?);
            }
            "--smoke-test" => smoke_test = true,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    let Some(platform) = platform else {
        bail!("package requires --platform <macos-arm64|macos-x64|windows-x64|linux-x64>");
    };
    if !(1..=2).contains(&pos.len()) {
        bail!("Usage: cargo xtask package --platform <platform> [--smoke-test] <binary> [outdir]");
    }
    Ok(Command::Package { platform, smoke_test, binary: PathBuf::from(pos[0]), outdir: pos.get(1).map(PathBuf::from) })
}

fn parse_bundle_macos(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask bundle-macos <binary> <app-name> <bundle-id> [outdir]\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if !(3..=4).contains(&pos.len()) {
        bail!("Usage: cargo xtask bundle-macos <binary> <app-name> <bundle-id> [outdir]");
    }
    Ok(Command::BundleMacos {
        binary: PathBuf::from(pos[0]),
        app_name: pos[1].to_owned(),
        bundle_id: pos[2].to_owned(),
        outdir: pos.get(3).map(PathBuf::from),
    })
}

fn parse_sign_macos(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask sign-macos <app> <output>\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if pos.len() != 2 {
        bail!("Usage: cargo xtask sign-macos <app> <output>");
    }
    Ok(Command::SignMacos { app: PathBuf::from(pos[0]), output: PathBuf::from(pos[1]) })
}

fn parse_bundle_linux(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask bundle-linux <binary> [outdir]\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if !(1..=2).contains(&pos.len()) {
        bail!("Usage: cargo xtask bundle-linux <binary> [outdir]");
    }
    Ok(Command::BundleLinux { binary: PathBuf::from(pos[0]), outdir: pos.get(1).map(PathBuf::from) })
}

fn parse_checksum(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask checksum --version <version> <dir>\n".to_owned()));
    }
    let mut version: Option<String> = None;
    let pos = collect_positionals(args, |flag, all, idx| {
        if let Some(val) = flag.strip_prefix("--version=") {
            version = Some(val.to_owned());
            return Ok(true);
        }
        if flag == "--version" {
            version = Some(next_flag_value(all, idx, "--version")?.to_owned());
            return Ok(true);
        }
        Ok(false)
    })?;
    let Some(version) = version else {
        bail!("checksum requires --version <version>");
    };
    if pos.len() != 1 {
        bail!("Usage: cargo xtask checksum --version <version> <dir>");
    }
    Ok(Command::Checksum { version, dir: PathBuf::from(pos[0]) })
}

fn parse_tap_update(args: &[String]) -> Result<Command> {
    if wants_help(args) {
        return Ok(Command::Help("Usage: cargo xtask tap-update <version> <sums-file> [cask]\n".to_owned()));
    }
    let pos = collect_positionals(args, |_, _, _| Ok(false))?;
    if !(2..=3).contains(&pos.len()) {
        bail!("Usage: cargo xtask tap-update <version> <sums-file> [cask]");
    }
    Ok(Command::TapUpdate {
        version: pos[0].to_owned(),
        sums_file: PathBuf::from(pos[1]),
        cask: pos.get(2).copied().unwrap_or("flowie").to_owned(),
    })
}

fn parse_crate(args: &[String]) -> Result<Command> {
    const HELP: &str = "\
Usage: cargo xtask crate <subcommand> [args...]

Subcommands:
  status                        Show version, latest <crate>-v* tag, and changed files per crate
  check [--quick] [<crate>...]  Verify metadata, packaging, tests, doctests, wasm, and docs
  bump <crate> <version>        Bump crate Cargo.toml, root Cargo.toml, CHANGELOG.md, and Cargo.lock
  notes <crate> [<version>]     Print release notes for <version> (default: crate Cargo.toml version)
  version <crate>               Print <crate> version from crates/<crate>/Cargo.toml
  tag <crate>                   Verify clean tree & checks, then create <crate>-v<version> tag
  publish <crate> [--dry-run]   Run cargo publish --locked -p <crate> [--dry-run]
";
    let Some((sub, rest)) = args.split_first() else {
        return Ok(Command::Help(HELP.to_owned()));
    };
    if matches!(sub.as_str(), "-h" | "--help" | "help") {
        return Ok(Command::Help(HELP.to_owned()));
    }
    if wants_help(rest) {
        return Ok(Command::Help(HELP.to_owned()));
    }
    let cmd = match sub.as_str() {
        "status" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if !pos.is_empty() {
                bail!("crate status takes no arguments");
            }
            crates_release::CrateCommand::Status
        }
        "check" => {
            let mut quick = false;
            let pos = collect_positionals(rest, |flag, _, _| {
                if flag == "--quick" {
                    quick = true;
                    return Ok(true);
                }
                Ok(false)
            })?;
            crates_release::CrateCommand::Check { quick, crates: pos.into_iter().map(ToOwned::to_owned).collect() }
        }
        "bump" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if pos.len() != 2 {
                bail!("Usage: cargo xtask crate bump <crate> <version>");
            }
            crates_release::CrateCommand::Bump { crate_name: pos[0].to_owned(), version: pos[1].to_owned() }
        }
        "notes" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if !(1..=2).contains(&pos.len()) {
                bail!("Usage: cargo xtask crate notes <crate> [<version>]");
            }
            crates_release::CrateCommand::Notes { crate_name: pos[0].to_owned(), version: pos.get(1).map(|s| (*s).to_owned()) }
        }
        "version" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if pos.len() != 1 {
                bail!("Usage: cargo xtask crate version <crate>");
            }
            crates_release::CrateCommand::Version { crate_name: pos[0].to_owned() }
        }
        "tag" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if pos.len() != 1 {
                bail!("Usage: cargo xtask crate tag <crate>");
            }
            crates_release::CrateCommand::Tag { crate_name: pos[0].to_owned() }
        }
        "publish" => {
            let mut dry_run = false;
            let pos = collect_positionals(rest, |flag, _, _| {
                if flag == "--dry-run" {
                    dry_run = true;
                    return Ok(true);
                }
                Ok(false)
            })?;
            if pos.len() != 1 {
                bail!("Usage: cargo xtask crate publish <crate> [--dry-run]");
            }
            crates_release::CrateCommand::Publish { crate_name: pos[0].to_owned(), dry_run }
        }
        other => bail!("unknown crate subcommand '{other}'"),
    };
    Ok(Command::Crate(cmd))
}

fn parse_web(args: &[String]) -> Result<Command> {
    const HELP: &str = "\
Usage: cargo xtask web <subcommand> [args...]

Subcommands:
  tools [wasm-bindgen|wasm-opt|cargo-about]...  Ensure prebuilt web tools in target/wasm-tools/
  check                                         Run flowie-wasm tests under Node
  build                                         Compile flowie-app wasm and build web/dist
";
    let Some((sub, rest)) = args.split_first() else {
        return Ok(Command::Help(HELP.to_owned()));
    };
    if matches!(sub.as_str(), "-h" | "--help" | "help") || wants_help(rest) {
        return Ok(Command::Help(HELP.to_owned()));
    }
    match sub.as_str() {
        "tools" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            let mut tools = Vec::with_capacity(pos.len());
            for raw in pos {
                tools.push(web::WebTool::parse(raw)?);
            }
            Ok(Command::WebTools(tools))
        }
        "check" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if !pos.is_empty() {
                bail!("web check takes no arguments");
            }
            Ok(Command::WebCheck)
        }
        "build" => {
            let pos = collect_positionals(rest, |_, _, _| Ok(false))?;
            if !pos.is_empty() {
                bail!("web build takes no arguments");
            }
            Ok(Command::WebBuild)
        }
        other => bail!("unknown web subcommand '{other}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn parses_all_subcommands_cleanly() {
        assert_eq!(
            parse_args(&s(&["check-notes", "1.2.3", "--github"])).unwrap(),
            Command::CheckNotes { print_version: false, check: false, github: true, version: Some("1.2.3".to_owned()) }
        );
        assert_eq!(
            parse_args(&s(&["package", "--platform", "macos-arm64", "--smoke-test", "bin/flowie", "dist"])).unwrap(),
            Command::Package {
                platform: package::Platform::MacosArm64,
                smoke_test: true,
                binary: PathBuf::from("bin/flowie"),
                outdir: Some(PathBuf::from("dist")),
            }
        );
        assert_eq!(
            parse_args(&s(&["checksum", "--version=1.2.4", "dist"])).unwrap(),
            Command::Checksum { version: "1.2.4".to_owned(), dir: PathBuf::from("dist") }
        );
        assert_eq!(
            parse_args(&s(&["tap-update", "1.2.4", "dist/SHA256SUMS.txt"])).unwrap(),
            Command::TapUpdate { version: "1.2.4".to_owned(), sums_file: PathBuf::from("dist/SHA256SUMS.txt"), cask: "flowie".to_owned() }
        );
        assert_eq!(
            parse_args(&s(&["crate", "check", "--quick", "midrank"])).unwrap(),
            Command::Crate(crates_release::CrateCommand::Check { quick: true, crates: vec!["midrank".to_owned()] })
        );
        assert_eq!(
            parse_args(&s(&["web", "tools", "wasm-bindgen", "wasm-opt"])).unwrap(),
            Command::WebTools(vec![web::WebTool::WasmBindgen, web::WebTool::WasmOpt])
        );
    }

    #[test]
    fn rejects_conflicting_or_unknown_flags() {
        assert!(parse_args(&s(&["check-notes", "--check", "--github"])).is_err());
        assert!(parse_args(&s(&["package", "--platform", "freebsd", "bin"])).is_err());
        assert!(parse_args(&s(&["web", "tools", "nope"])).is_err());
        assert!(parse_args(&s(&["unknown"])).is_err());
    }
}
