"""Shared desktop bench build, fixture identity and percentile convention."""
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess


ROOT = Path(__file__).resolve().parents[2]


def run(*args, **kwargs):
    return subprocess.run(args, check=True, text=True, **kwargs)


def cargo_build_executable(cargo_args, target_name, *, release=True):
    cmd = ["cargo", "build"]
    if release:
        cmd.append("--release")
    cmd.extend(["--locked", *cargo_args, "--message-format=json-render-diagnostics"])
    build = run(*cmd, cwd=ROOT, stdout=subprocess.PIPE)
    for line in build.stdout.splitlines():
        artifact = json.loads(line)
        if (artifact.get("reason") == "compiler-artifact"
                and artifact.get("target", {}).get("name") == target_name
                and artifact.get("executable")):
            return Path(artifact["executable"])
    raise RuntimeError(f"Cargo did not report executable for target {target_name!r}")


def build_bench(*, release=True):
    args = ["--no-default-features", "-p", "flowie-app", "--bench", "super_outline"]
    return cargo_build_executable(args, "super_outline", release=release)


def describe(path):
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(chunk)
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": digest.hexdigest()}


def percentiles(values):
    """Median and nearest-rank P95 in the original units. Round only for display."""
    ordered = sorted(values)
    if not ordered:
        raise ValueError("cannot summarize empty sample list")
    return statistics.median(ordered), ordered[math.ceil(0.95 * len(ordered)) - 1]
