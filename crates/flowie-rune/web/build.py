"""Turn a compiled Flowie Rune cdylib into a static site. No npm install needed."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BINDGEN = "0.2.130"
INTER = ("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf")
FONT_LICENSES = ("Inter-LICENSE.txt", "IBMPlexMono-LICENSE.txt")


def rune_assets(checkout):
    """Find Rune's assets without fetching dependencies or compiling anything."""
    if checkout is not None:
        checkout = checkout.resolve()
        # Also accept an unpacked source archive on a packaging-only machine.
        if (checkout / ".git").exists() and shutil.which("git"):
            rev = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=checkout, text=True,
            ).strip()
            lock = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
            if not any(line.startswith('source = "git+https://github.com/anomalyco/rune?')
                       and line.endswith(f'#{rev}"') for line in lock.splitlines()):
                raise ValueError(f"Rune checkout {rev} does not match Cargo.lock")
        return checkout / "crates" / "rune" / "assets"

    # Cargo knows its own checkout layout, custom CARGO_HOME and source overrides.
    # Use the same platform and lockfile that produced the browser cdylib.
    result = subprocess.run([
        "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
        "--filter-platform", "wasm32-unknown-unknown",
        "--manifest-path", str(HERE.parent / "Cargo.toml"),
    ], cwd=ROOT, capture_output=True, encoding="utf-8")
    if result.returncode:
        raise ValueError(result.stderr.strip() or "cargo metadata failed")
    packages = [p for p in json.loads(result.stdout)["packages"] if p["name"] == "rune"]
    if len(packages) != 1:
        raise ValueError("Could not identify a unique Rune dependency")
    return Path(packages[0]["manifest_path"]).parent / "assets"


def rune_files(checkout):
    assets = rune_assets(checkout)
    # The wasm embeds IBM Plex Mono and a small first-paint Inter subset.
    # Rune fetches the three larger web faces by bare filename beside flowie.js.
    files = [assets / "web" / name for name in INTER]
    files.extend(assets / name for name in FONT_LICENSES)
    for file in files:
        if not file.is_file() or file.stat().st_size == 0:
            raise ValueError(f"Missing Rune font asset: {file}")
    return files


def stamp(file):
    digest = hashlib.sha256()
    with file.open("rb") as stream:
        for part in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(part)
    return digest.hexdigest()[:16]


def render(stage, filename, dependencies):
    source = (HERE / filename).read_text(encoding="utf-8")
    for name in dependencies:
        source = source.replace(f'"./{name}"', f'"./{name}?v={stamp(stage / name)}"')
    (stage / filename).write_text(source, encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wasm", type=Path, required=True, help="Compiled flowie_rune.wasm")
    parser.add_argument("--out", type=Path, required=True, help="Directory to serve over HTTP")
    parser.add_argument("--rune-root", type=Path,
                        help="Rune source root matching Cargo.lock (skip offline Cargo discovery)")
    args = parser.parse_args()
    wasm, out = args.wasm.resolve(), args.out.resolve()
    if not wasm.is_file():
        parser.error(f"Missing WebAssembly module: {wasm}")
    if out == HERE or out in HERE.parents:
        parser.error("Use a separate output directory, e.g. target/rune-web")
    cli = shutil.which("wasm-bindgen")
    if not cli or subprocess.check_output([cli, "--version"], text=True).strip() != f"wasm-bindgen {BINDGEN}":
        parser.error(f"Install wasm-bindgen-cli {BINDGEN} and include it in PATH")
    try:
        rune = rune_files(args.rune_root)
    except (ValueError, OSError, subprocess.CalledProcessError) as err:
        parser.error(f"{err}\nProvide --rune-root pointing at the Rune source pinned in Cargo.lock")

    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        stage = Path(temp)
        subprocess.run([
            cli, "--target", "web", "--out-name", "flowie", "--no-typescript",
            "--out-dir", str(stage), str(wasm),
        ], check=True)
        for file in rune:
            shutil.copyfile(file, stage / file.name)
        fonts = stage / "fonts"
        fonts.mkdir()
        shutil.copyfile(ROOT / "crates/flowie-app/assets/web-fonts/FlowieSymbols.ttf", fonts / "FlowieSymbols.ttf")
        public = ROOT / "web/public"
        shutil.copyfile(public / "NotoSansSC.OFL.txt", fonts / "NotoSansSC.OFL.txt")
        for icon in ("apple-touch-icon.png", "icon-192.png"):
            shutil.copyfile(public / "icons" / icon, stage / icon)
        shutil.copyfile(HERE / "storage.js", stage / "storage.js")
        render(stage, "loader.js", ["storage.js", "flowie.js", "flowie_bg.wasm"])
        render(stage, "index.html", ["flowie.js", "loader.js"])
        # Include generated snippets and publish the entrypoint last. No files
        # belonging to the static host are removed during an incremental build.
        for file in sorted(stage.rglob("*"), key=lambda f: f.name == "index.html"):
            if file.is_file():
                dest = out / file.relative_to(stage)
                dest.parent.mkdir(parents=True, exist_ok=True)
                file.replace(dest)
    print(f"Flowie Rune Web: {out}")


if __name__ == "__main__":
    main()
