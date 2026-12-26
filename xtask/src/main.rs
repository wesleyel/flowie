//! Flowie repository automation CLI (`cargo xtask <command>`).

use std::path::PathBuf;

use anyhow::{bail, Result};
use lexopt::{Arg, Parser};
use xtask::{checksum, crates_release, formats, notes, package, private_apis, smoke, tap_update, web};

const HELP_ROOT: &str = "\
Flowie engineering and release automation

Usage: cargo xtask <command> [options]

Commands:
  check-notes        Validate or render bilingual release notes from CHANGELOG*.md
  check-formats      Check SQLite format snapshots, SemVer freezes, and SQL writes
  check-private-apis Check macOS GPUI patch & optionally scan a binary for private APIs
  smoke-mcp          Smoke-test a built `flowie` binary over MCP stdio JSON-RPC
  package        Package, optionally smoke-test, and output a desktop archive
  bundle-macos   Wrap a macOS binary into a minimal `.app` bundle
  sign-macos     Sign and notarize a macOS `.app` bundle into `.dmg` or `.zip`
  bundle-linux   Package a Linux binary into `.tar.gz` and `.AppImage`
  checksum       Verify desktop release assets and generate `SHA256SUMS.txt`
  tap-update     Update a Homebrew cask in `$FLOWIE_TAP_REPO` from `SHA256SUMS.txt`
  crate          Verify, bump, tag, and publish standalone crates.io crates
  web            Install prebuilt wasm tools, run `flowie-wasm` tests, and build `web/dist`
";

const HELP_WEB: &str = "\
Usage: cargo xtask web <subcommand> [args...]

Subcommands:
  tools [wasm-bindgen|wasm-opt|cargo-about]...  Ensure prebuilt web tools in target/wasm-tools/
  check                                         Run flowie-wasm tests under Node
  build                                         Compile flowie-app wasm and build web/dist
";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help(String),
    CheckNotes { print_version: bool, check: bool, github: bool, version: Option<String> },
    CheckFormats { version: Option<String> },
    CheckPrivateApis { binary: Option<PathBuf> },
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
    let command = parse(Parser::from_env())?;
    let root = xtask::repo_root();
    match command {
        Command::Help(text) => {
            print!("{text}");
            Ok(())
        }
        Command::CheckNotes { print_version, check, github, version } => {
            let mode = match (print_version, check, version) {
                (true, _, _) => notes::NotesMode::PrintVersion,
                (_, true, _) => notes::NotesMode::Check,
                (_, _, Some(version)) => notes::NotesMode::Render { version, github },
                _ => bail!("expected --print-version, --check, or a release version (e.g. 1.2.3)"),
            };
            notes::run(&root, mode)
        }
        Command::CheckFormats { version } => formats::run(&root, version.as_deref()),
        Command::CheckPrivateApis { binary } => private_apis::run(&root, binary.as_deref()),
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

fn parse(mut parser: Parser) -> Result<Command> {
    let Some(sub) = subcommand(&mut parser)? else {
        return Ok(Command::Help(HELP_ROOT.to_owned()));
    };
    match sub.as_str() {
        "check-notes" => {
            let (mut print_version, mut check, mut github) = (false, false, false);
            let free = scan(&mut parser, |flag, _| {
                match flag {
                    "--print-version" => print_version = true,
                    "--check" => check = true,
                    "--github" => github = true,
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            let version = at_most_one(free, "check-notes")?.into_iter().next();
            if print_version && (check || github || version.is_some()) {
                bail!("--print-version cannot be combined with --check, --github, or <version>");
            }
            if check && (github || version.is_some()) {
                bail!("--check cannot be combined with --github or <version>");
            }
            Ok(Command::CheckNotes { print_version, check, github, version })
        }
        "check-formats" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            Ok(Command::CheckFormats { version: at_most_one(free, "check-formats")?.into_iter().next() })
        }
        "check-private-apis" => {
            let mut binary: Option<PathBuf> = None;
            let free = scan(&mut parser, |flag, parser| {
                match flag {
                    "--binary" => binary = Some(PathBuf::from(value(parser)?)),
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            no_args(free, "check-private-apis [--binary <path>]")?;
            Ok(Command::CheckPrivateApis { binary })
        }
        "smoke-mcp" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            Ok(Command::SmokeMcp { binary: PathBuf::from(exactly(free, 1, "smoke-mcp <binary>")?[0].clone()) })
        }
        "package" => {
            let mut platform: Option<package::Platform> = None;
            let mut smoke_test = false;
            let free = scan(&mut parser, |flag, parser| {
                match flag {
                    "--platform" => platform = Some(package::Platform::parse(&value(parser)?)?),
                    "--smoke-test" => smoke_test = true,
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            let Some(platform) = platform else {
                bail!("package requires --platform <macos-arm64|macos-x64|windows-x64|linux-x64>");
            };
            let free = between(free, 1, 2, "package --platform <platform> [--smoke-test] <binary> [outdir]")?;
            Ok(Command::Package { platform, smoke_test, binary: PathBuf::from(free[0].clone()), outdir: free.get(1).map(PathBuf::from) })
        }
        "bundle-macos" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            let free = between(free, 3, 4, "bundle-macos <binary> <app-name> <bundle-id> [outdir]")?;
            Ok(Command::BundleMacos {
                binary: PathBuf::from(free[0].clone()),
                app_name: free[1].clone(),
                bundle_id: free[2].clone(),
                outdir: free.get(3).map(PathBuf::from),
            })
        }
        "sign-macos" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            let free = exactly(free, 2, "sign-macos <app> <output>")?;
            Ok(Command::SignMacos { app: PathBuf::from(free[0].clone()), output: PathBuf::from(free[1].clone()) })
        }
        "bundle-linux" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            let free = between(free, 1, 2, "bundle-linux <binary> [outdir]")?;
            Ok(Command::BundleLinux { binary: PathBuf::from(free[0].clone()), outdir: free.get(1).map(PathBuf::from) })
        }
        "checksum" => {
            let mut version: Option<String> = None;
            let free = scan(&mut parser, |flag, parser| {
                match flag {
                    "--version" => version = Some(value(parser)?),
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            let Some(version) = version else { bail!("checksum requires --version <version>") };
            let free = exactly(free, 1, "checksum --version <version> <dir>")?;
            Ok(Command::Checksum { version, dir: PathBuf::from(free[0].clone()) })
        }
        "tap-update" => {
            let free = scan(&mut parser, |_, _| Ok(false))?;
            let free = between(free, 2, 3, "tap-update <version> <sums-file> [cask]")?;
            Ok(Command::TapUpdate {
                version: free[0].clone(),
                sums_file: PathBuf::from(free[1].clone()),
                cask: free.get(2).cloned().unwrap_or_else(|| "flowie".to_owned()),
            })
        }
        "crate" => parse_crate(&mut parser).map(Command::Crate),
        "web" => parse_web(&mut parser),
        other => bail!("unknown xtask command '{other}'; run `cargo xtask --help`"),
    }
}

fn parse_crate(parser: &mut Parser) -> Result<crates_release::CrateCommand> {
    let Some(sub) = subcommand(parser)? else {
        return Ok(crates_release::CrateCommand::Help);
    };
    let cmd = match sub.as_str() {
        "status" => {
            no_args(scan(parser, |_, _| Ok(false))?, "crate status")?;
            crates_release::CrateCommand::Status
        }
        "check" => {
            let mut quick = false;
            let free = scan(parser, |flag, _| {
                match flag {
                    "--quick" => quick = true,
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            crates_release::CrateCommand::Check { quick, crates: free }
        }
        "bump" => {
            let free = exactly(scan(parser, |_, _| Ok(false))?, 2, "crate bump <crate> <version>")?;
            crates_release::CrateCommand::Bump { crate_name: free[0].clone(), version: free[1].clone() }
        }
        "notes" => {
            let free = between(scan(parser, |_, _| Ok(false))?, 1, 2, "crate notes <crate> [<version>]")?;
            crates_release::CrateCommand::Notes { crate_name: free[0].clone(), version: free.get(1).cloned() }
        }
        "version" => {
            let free = exactly(scan(parser, |_, _| Ok(false))?, 1, "crate version <crate>")?;
            crates_release::CrateCommand::Version { crate_name: free[0].clone() }
        }
        "tag" => {
            let free = exactly(scan(parser, |_, _| Ok(false))?, 1, "crate tag <crate>")?;
            crates_release::CrateCommand::Tag { crate_name: free[0].clone() }
        }
        "publish" => {
            let mut dry_run = false;
            let free = scan(parser, |flag, _| {
                match flag {
                    "--dry-run" => dry_run = true,
                    _ => return Ok(false),
                }
                Ok(true)
            })?;
            let free = exactly(free, 1, "crate publish <crate> [--dry-run]")?;
            crates_release::CrateCommand::Publish { crate_name: free[0].clone(), dry_run }
        }
        other => bail!("unknown crate subcommand '{other}'"),
    };
    Ok(cmd)
}

fn parse_web(parser: &mut Parser) -> Result<Command> {
    let Some(sub) = subcommand(parser)? else {
        return Ok(Command::Help(HELP_WEB.to_owned()));
    };
    match sub.as_str() {
        "tools" => {
            let free = scan(parser, |_, _| Ok(false))?;
            let mut tools = Vec::with_capacity(free.len());
            for raw in free {
                tools.push(web::WebTool::parse(&raw)?);
            }
            Ok(Command::WebTools(tools))
        }
        "check" => {
            no_args(scan(parser, |_, _| Ok(false))?, "web check")?;
            Ok(Command::WebCheck)
        }
        "build" => {
            no_args(scan(parser, |_, _| Ok(false))?, "web build")?;
            Ok(Command::WebBuild)
        }
        other => bail!("unknown web subcommand '{other}'"),
    }
}

/// The subcommand name, or `None` for help.
fn subcommand(parser: &mut Parser) -> Result<Option<String>> {
    let Some(arg) = parser.next()? else { return Ok(None) };
    match arg {
        Arg::Value(v) => Ok(Some(v.into_string().map_err(|_| anyhow::anyhow!("arguments must be valid UTF-8"))?)),
        Arg::Long("help") | Arg::Long("version") | Arg::Short('h') | Arg::Short('V') => Ok(None),
        Arg::Long(name) => bail!("unknown option '--{name}'"),
        Arg::Short(c) => bail!("unknown option '-{c}'"),
    }
}

fn value(parser: &mut Parser) -> Result<String> {
    match parser.value()?.into_string() {
        Ok(v) => Ok(v),
        Err(_) => bail!("option values must be valid UTF-8"),
    }
}

/// Positionals of a subcommand, with flags handled by `on_flag`.
fn scan(parser: &mut Parser, mut on_flag: impl FnMut(&str, &mut Parser) -> Result<bool>) -> Result<Vec<String>> {
    enum Next {
        Flag(String),
        Free(String),
    }
    let mut free = Vec::new();
    while let Some(arg) = parser.next()? {
        let next = match arg {
            Arg::Long(name) => Next::Flag(format!("--{name}")),
            Arg::Short(c) => Next::Flag(format!("-{c}")),
            Arg::Value(v) => Next::Free(v.into_string().map_err(|_| anyhow::anyhow!("arguments must be valid UTF-8"))?),
        };
        match next {
            Next::Flag(flag) => {
                let known = on_flag(&flag, parser)?;
                if !known {
                    bail!("unknown option '{flag}'");
                }
            }
            Next::Free(value) => free.push(value),
        }
    }
    Ok(free)
}

fn no_args(free: Vec<String>, usage: &str) -> Result<()> {
    between(free, 0, 0, usage).map(|_| ())
}

fn at_most_one(free: Vec<String>, usage: &str) -> Result<Vec<String>> {
    between(free, 0, 1, usage)
}

fn exactly(free: Vec<String>, n: usize, usage: &str) -> Result<Vec<String>> {
    between(free, n, n, usage)
}

fn between(free: Vec<String>, min: usize, max: usize, usage: &str) -> Result<Vec<String>> {
    if free.len() < min || free.len() > max {
        bail!("Usage: cargo xtask {usage}");
    }
    Ok(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command> {
        let argv: Vec<std::ffi::OsString> = std::iter::once("xtask".into()).chain(args.iter().map(Into::into)).collect();
        parse(Parser::from_iter(argv))
    }

    #[test]
    fn parses_all_subcommands_cleanly() {
        assert_eq!(
            parse_args(&["check-notes", "1.2.3", "--github"]).unwrap(),
            Command::CheckNotes { print_version: false, check: false, github: true, version: Some("1.2.3".to_owned()) }
        );
        assert_eq!(
            parse_args(&["check-private-apis", "--binary", "target/release/flowie"]).unwrap(),
            Command::CheckPrivateApis { binary: Some(PathBuf::from("target/release/flowie")) }
        );
        assert_eq!(parse_args(&["check-private-apis"]).unwrap(), Command::CheckPrivateApis { binary: None });
        assert_eq!(
            parse_args(&["package", "--platform", "macos-arm64", "--smoke-test", "bin/flowie"]).unwrap(),
            Command::Package {
                platform: package::Platform::MacosArm64,
                smoke_test: true,
                binary: PathBuf::from("bin/flowie"),
                outdir: None,
            }
        );
        assert_eq!(
            parse_args(&["checksum", "--version=1.2.4", "dist"]).unwrap(),
            Command::Checksum { version: "1.2.4".to_owned(), dir: PathBuf::from("dist") }
        );
        assert_eq!(
            parse_args(&["tap-update", "1.2.4", "dist/SHA256SUMS.txt"]).unwrap(),
            Command::TapUpdate { version: "1.2.4".to_owned(), sums_file: PathBuf::from("dist/SHA256SUMS.txt"), cask: "flowie".to_owned() }
        );
        assert_eq!(
            parse_args(&["crate", "check", "--quick", "midrank"]).unwrap(),
            Command::Crate(crates_release::CrateCommand::Check { quick: true, crates: vec!["midrank".to_owned()] })
        );
        assert_eq!(
            parse_args(&["web", "tools", "wasm-bindgen", "wasm-opt"]).unwrap(),
            Command::WebTools(vec![web::WebTool::WasmBindgen, web::WebTool::WasmOpt])
        );
        assert!(matches!(parse_args(&[]).unwrap(), Command::Help(text) if text == HELP_ROOT));
        assert!(matches!(parse_args(&["--help"]).unwrap(), Command::Help(text) if text == HELP_ROOT));
        assert!(matches!(parse_args(&["crate"]).unwrap(), Command::Crate(crates_release::CrateCommand::Help)));
        assert!(matches!(parse_args(&["crate", "--help"]).unwrap(), Command::Crate(crates_release::CrateCommand::Help)));
    }

    #[test]
    fn rejects_conflicting_or_unknown_flags() {
        assert!(parse_args(&["check-notes", "--check", "--github"]).is_err());
        assert!(parse_args(&["package", "--platform", "freebsd", "bin"]).is_err());
        assert!(parse_args(&["package", "bin"]).is_err());
        assert!(parse_args(&["web", "tools", "nope"]).is_err());
        assert!(parse_args(&["unknown"]).is_err());
        assert!(parse_args(&["smoke-mcp"]).is_err());
        assert!(parse_args(&["smoke-mcp", "a", "b"]).is_err());
        assert!(parse_args(&["crate", "bump", "midrank"]).is_err());
    }
}
