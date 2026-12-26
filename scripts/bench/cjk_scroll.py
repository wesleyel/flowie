#!/usr/bin/env python3
"""Run interleaved, process-isolated GPUI CJK scroll benchmarks using a pre-compiled `flowie-debug` binary."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import math
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
from typing import Any


ROOT = Path(__file__).resolve().parents[2]

GROUPS: list[tuple[str, str, str]] = [
    ("plain", "closed", "cjk_plain_sidebar_closed"),
    ("plain", "open", "cjk_plain_sidebar_open"),
    ("tag", "closed", "cjk_single_tag_sidebar_closed"),
    ("tag", "open", "cjk_single_tag_sidebar_open"),
    ("math", "closed", "cjk_single_math_sidebar_closed"),
    ("math", "open", "cjk_single_math_sidebar_open"),
]


def quantile_nearest_rank(values: list[float], q: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = min(len(ordered) - 1, max(0, math.ceil(q * len(ordered)) - 1))
    return ordered[idx]


def summarize(values: list[float]) -> dict[str, Any]:
    ordered = sorted(values)
    return {
        "n": len(ordered),
        "p50": round(statistics.median(ordered), 4),
        "p95": round(quantile_nearest_rank(ordered, 0.95), 4),
        "mean": round(statistics.fmean(ordered), 4),
        "stdev": round(statistics.stdev(ordered), 4) if len(ordered) >= 2 else 0.0,
        "min": round(ordered[0], 4),
        "max": round(ordered[-1], 4),
    }


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def build_interleaved_schedule(repeats: int) -> list[dict[str, Any]]:
    """Counterbalanced cyclic + ABBA-mirrored schedule across `repeats` blocks."""
    g = len(GROUPS)
    schedule: list[dict[str, Any]] = []
    for block in range(repeats):
        shift = ((block // 2) * 2) % g
        for pos in range(g):
            rotated = (pos + shift) % g
            idx = rotated if (block % 2 == 0) else ((g - 1 - pos + shift) % g)
            content, sidebar, label = GROUPS[idx]
            schedule.append(
                {
                    "slot": len(schedule) + 1,
                    "repeat": block + 1,
                    "content": content,
                    "sidebar": sidebar,
                    "group": label,
                }
            )
    return schedule


def git_info() -> dict[str, Any]:
    sha = subprocess.run(
        ["git", "--no-pager", "rev-parse", "HEAD"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    status = subprocess.run(
        ["git", "--no-pager", "status", "--porcelain"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.splitlines()
    return {"head_sha": sha, "dirty_files": status}


def run_bench_slot(
    binary: Path,
    content: str,
    sidebar: str,
    nodes: int,
    chars: int,
    warmup: int,
    frames: int,
    out_json: Path,
) -> dict[str, Any]:
    cmd = [
        str(binary),
        "bench-ui",
        "--scenario",
        "cjk-scroll",
        "--content",
        content,
        "--sidebar",
        sidebar,
        "--nodes",
        str(nodes),
        "--chars",
        str(chars),
        "--warmup",
        str(warmup),
        "--frames",
        str(frames),
        "--out",
        str(out_json),
    ]
    subprocess.run(cmd, cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    return json.loads(out_json.read_text(encoding="utf-8"))


def validate_scene(
    scene: dict[str, Any],
    expected_content: str,
    expected_sidebar_open: bool,
    expected_nodes: int,
    expected_chars: int,
    expected_frames: int,
    ref_geometry: dict[str, Any] | None,
) -> dict[str, Any]:
    sc = scene["scroll"]
    if int(scene["frames"]) != expected_frames or len(sc["frame_samples_ms"]) != expected_frames:
        raise RuntimeError(f"unexpected frame sample count in {scene['scene']}")
    if bool(sc["sidebar_open"]) != expected_sidebar_open:
        raise RuntimeError(f"sidebar_open mismatch in {scene['scene']}")
    if int(sc["visible_chars_per_row"]) != expected_chars:
        raise RuntimeError(f"visible_chars_per_row mismatch in {scene['scene']}")
    if int(sc["moved_frames"]) != expected_frames:
        raise RuntimeError(
            f"scroll failed to move on every frame in {scene['scene']}: {sc['moved_frames']}/{expected_frames}"
        )
    if float(sc["peak_scroll_px"]) <= float(sc["start_scroll_px"]) + 100.0:
        raise RuntimeError(f"insufficient peak scroll displacement in {scene['scene']}")

    if expected_content == "plain":
        if int(sc["parsed_tag_count"]) != 0 or int(sc["parsed_math_count"]) != 0:
            raise RuntimeError(f"plain scene unexpectedly parsed tags/math: {sc}")
    elif expected_content == "tag":
        if int(sc["parsed_tag_count"]) != expected_nodes or int(sc["parsed_math_count"]) != 0:
            raise RuntimeError(f"tag scene failed tag parse verification: {sc}")
    elif expected_content == "math":
        if int(sc["parsed_tag_count"]) != 0 or int(sc["parsed_math_count"]) != expected_nodes:
            raise RuntimeError(f"math scene failed math parse verification: {sc}")

    geom = {
        "viewport_width": float(sc["viewport_width"]),
        "viewport_height": float(sc["viewport_height"]),
        "scale_factor": float(sc["scale_factor"]),
        "list_viewport_height": float(sc["list_viewport_height"]),
        "content_column_width": float(sc["content_column_width"]),
        "first_row_height_px": float(sc["first_row_height_px"]),
        "mounted_visible_rows": int(sc["mounted_visible_rows"]),
        "mounted_visible_chars": int(sc["mounted_visible_chars"]),
        "end_scroll_px": float(sc["end_scroll_px"]),
        "peak_scroll_px": float(sc["peak_scroll_px"]),
        "end_top_item": int(sc["end_top_item"]),
    }
    if ref_geometry is not None:
        for key in ("viewport_width", "viewport_height", "list_viewport_height", "content_column_width"):
            if abs(geom[key] - ref_geometry[key]) > 0.5:
                raise RuntimeError(
                    f"geometry drift on {key} in {scene['scene']}: {geom[key]} vs {ref_geometry[key]}"
                )
        if geom["mounted_visible_chars"] != ref_geometry["mounted_visible_chars"]:
            raise RuntimeError(
                f"visible character count drift in {scene['scene']}: "
                f"{geom['mounted_visible_chars']} vs {ref_geometry['mounted_visible_chars']}"
            )
        if abs(geom["end_scroll_px"] - ref_geometry["end_scroll_px"]) > 1.5:
            raise RuntimeError(
                f"scroll displacement drift in {scene['scene']}: "
                f"{geom['end_scroll_px']} vs {ref_geometry['end_scroll_px']}"
            )
    return geom


def format_markdown_summary(summary: dict[str, Any]) -> str:
    lines = [
        "# GPUI CJK Scroll Benchmark Summary",
        "",
        f"- Git HEAD: `{summary['git']['head_sha']}`",
        f"- Binary: `{summary['binary']['path']}` (`sha256:{summary['binary']['sha256'][:16]}…`)",
        f"- Controls: `{summary['config']['repeats']}` interleaved repeats × `6` groups, "
        f"`{summary['config']['warmup']}` warmup frames + `{summary['config']['frames']}` measured frames/run, "
        f"`{summary['config']['chars']}` visible non-ws chars/row",
        f"- Viewport: `{summary['geometry']['viewport_width']:.0f}x{summary['geometry']['viewport_height']:.0f}` "
        f"(`@{summary['geometry']['scale_factor']:.1f}x`), reading column `{summary['geometry']['content_column_width']:.1f}px`, "
        f"`{summary['geometry']['mounted_visible_rows']}` mounted rows (`{summary['geometry']['mounted_visible_chars']}` visible chars), "
        f"peak scroll `{summary['geometry']['peak_scroll_px']:.1f}px`, end scroll `{summary['geometry']['end_scroll_px']:.1f}px`",
        "",
        "## Group Results (Headless Main-Thread CPU Layout + Paint + Input Hit-Test)",
        "",
        "| Group | Total Frames | Frame p50 (ms) | Frame p95 (ms) | Draw p50 (ms) | Draw p95 (ms) | Dispatch p50 (ms) | Run-level p50s (ms) | Run-level p95s (ms) | Rich Tokens/Row | Painted Quads |",
        "|---|---:|---:|---:|---:|---:|---:|---|---|---:|---:|",
    ]
    for _, _, label in GROUPS:
        g = summary["groups"][label]
        run_p50s = ", ".join(f"{v:.3f}" for v in g["run_frame_p50_ms"])
        run_p95s = ", ".join(f"{v:.3f}" for v in g["run_frame_p95_ms"])
        lines.append(
            f"| `{label}` | {g['pooled_frame_ms']['n']} | {g['pooled_frame_ms']['p50']:.3f} | "
            f"{g['pooled_frame_ms']['p95']:.3f} | {g['pooled_draw_ms']['p50']:.3f} | "
            f"{g['pooled_draw_ms']['p95']:.3f} | {g['pooled_dispatch_ms']['p50']:.4f} | "
            f"[{run_p50s}] | [{run_p95s}] | {g['rich_tokens_per_row']} | {g['quad_count']} |"
        )
    lines.append("")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="Path to pre-compiled flowie-debug binary")
    parser.add_argument("--repeats", type=int, default=4, help="Interleaved repetitions across all 6 groups (>= 3)")
    parser.add_argument("--warmup", type=int, default=36, help="Warmup scroll frames per process run")
    parser.add_argument("--frames", type=int, default=150, help="Measured scroll frames per process run (>= 120)")
    parser.add_argument("--nodes", type=int, default=360, help="Scrollable uniform CJK rows")
    parser.add_argument("--chars", type=int, default=150, help="Visible non-whitespace chars per scrollable row")
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=ROOT / "target/bench-data/cjk-scroll",
        help="Directory for raw per-slot JSONs and aggregated summary",
    )
    args = parser.parse_args()

    binary = args.bin.resolve()
    if not binary.is_file():
        parser.error(f"missing pre-compiled binary: {binary}")
    if args.repeats < 3:
        parser.error("--repeats must be >= 3 for interleaved replication")
    if args.frames < 120:
        parser.error("--frames must be >= 120")

    out_dir = args.out_dir.resolve()
    raw_dir = out_dir / "raw"
    raw_dir.mkdir(parents=True, exist_ok=True)

    # Untimed process-level cold warmup so dyld / Metal pipeline / CoreText server priming
    # does not bias Slot 1 of Block 1.
    with tempfile.TemporaryDirectory(prefix="flowie-cjk-prime-") as tmp:
        run_bench_slot(
            binary=binary,
            content="tag",
            sidebar="open",
            nodes=args.nodes,
            chars=args.chars,
            warmup=12,
            frames=24,
            out_json=Path(tmp) / "prime.json",
        )

    schedule = build_interleaved_schedule(args.repeats)
    ref_geometry: dict[str, Any] | None = None
    per_group_runs: dict[str, list[dict[str, Any]]] = {label: [] for _, _, label in GROUPS}
    slot_records: list[dict[str, Any]] = []

    for entry in schedule:
        slot = entry["slot"]
        rep = entry["repeat"]
        content = entry["content"]
        sidebar = entry["sidebar"]
        group = entry["group"]
        out_json = raw_dir / f"slot-{slot:02d}-r{rep}-{content}-{sidebar}.json"

        report = run_bench_slot(
            binary=binary,
            content=content,
            sidebar=sidebar,
            nodes=args.nodes,
            chars=args.chars,
            warmup=args.warmup,
            frames=args.frames,
            out_json=out_json,
        )
        scene = report["scenes"][0]
        geom = validate_scene(
            scene=scene,
            expected_content=content,
            expected_sidebar_open=(sidebar == "open"),
            expected_nodes=args.nodes,
            expected_chars=args.chars,
            expected_frames=args.frames,
            ref_geometry=ref_geometry,
        )
        if ref_geometry is None:
            ref_geometry = geom

        per_group_runs[group].append({"entry": entry, "file": str(out_json), "scene": scene})
        slot_records.append(
            {
                **entry,
                "raw_json": str(out_json),
                "frame_p50_ms": round(float(scene["p50_ms"]), 4),
                "frame_p95_ms": round(float(scene["p95_ms"]), 4),
                "draw_p50_ms": round(float(scene["scroll"]["draw_p50_ms"]), 4),
                "draw_p95_ms": round(float(scene["scroll"]["draw_p95_ms"]), 4),
                "dispatch_p50_ms": round(float(scene["scroll"]["dispatch_p50_ms"]), 4),
                "quad_count": int(scene["quad_count"]),
            }
        )
        print(
            f"[{slot:02d}/{len(schedule):02d}] r{rep} {group:30s} "
            f"frame p50={scene['p50_ms']:.3f}ms p95={scene['p95_ms']:.3f}ms "
            f"(draw p50={scene['scroll']['draw_p50_ms']:.3f}ms, quads={scene['quad_count']})",
            flush=True,
        )

    groups_summary: dict[str, Any] = {}
    for _, _, label in GROUPS:
        runs = per_group_runs[label]
        pooled_frames = [v for r in runs for v in r["scene"]["scroll"]["frame_samples_ms"]]
        pooled_draws = [v for r in runs for v in r["scene"]["scroll"]["draw_samples_ms"]]
        pooled_dispatches = [v for r in runs for v in r["scene"]["scroll"]["dispatch_samples_ms"]]
        first_sc = runs[0]["scene"]["scroll"]
        groups_summary[label] = {
            "runs": len(runs),
            "frames_per_run": args.frames,
            "warmup_frames_per_run": args.warmup,
            "content_kind": first_sc["content_kind"],
            "sidebar_open": first_sc["sidebar_open"],
            "rich_tokens_per_row": int(first_sc["rich_tokens_per_row"]),
            "quad_count": int(runs[0]["scene"]["quad_count"]),
            "parsed_tag_count": int(first_sc["parsed_tag_count"]),
            "parsed_math_count": int(first_sc["parsed_math_count"]),
            "mounted_visible_rows": int(first_sc["mounted_visible_rows"]),
            "mounted_visible_chars": int(first_sc["mounted_visible_chars"]),
            "moved_frames_per_run": [int(r["scene"]["scroll"]["moved_frames"]) for r in runs],
            "slots": [int(r["entry"]["slot"]) for r in runs],
            "run_frame_p50_ms": [round(float(r["scene"]["p50_ms"]), 4) for r in runs],
            "run_frame_p95_ms": [round(float(r["scene"]["p95_ms"]), 4) for r in runs],
            "run_draw_p50_ms": [round(float(r["scene"]["scroll"]["draw_p50_ms"]), 4) for r in runs],
            "run_draw_p95_ms": [round(float(r["scene"]["scroll"]["draw_p95_ms"]), 4) for r in runs],
            "run_dispatch_p50_ms": [round(float(r["scene"]["scroll"]["dispatch_p50_ms"]), 4) for r in runs],
            "run_dispatch_p95_ms": [round(float(r["scene"]["scroll"]["dispatch_p95_ms"]), 4) for r in runs],
            "pooled_frame_ms": summarize(pooled_frames),
            "pooled_draw_ms": summarize(pooled_draws),
            "pooled_dispatch_ms": summarize(pooled_dispatches),
            "raw_files": [r["file"] for r in runs],
        }

    summary = {
        "timestamp_utc": datetime.now(timezone.utc).isoformat(),
        "git": git_info(),
        "platform": {
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
        },
        "binary": {
            "path": str(binary),
            "bytes": binary.stat().st_size,
            "sha256": sha256_file(binary),
        },
        "config": {
            "repeats": args.repeats,
            "warmup": args.warmup,
            "frames": args.frames,
            "nodes": args.nodes,
            "chars": args.chars,
        },
        "geometry": ref_geometry,
        "schedule": slot_records,
        "groups": groups_summary,
    }

    (out_dir / "manifest.json").write_text(
        json.dumps({"git": summary["git"], "binary": summary["binary"], "config": summary["config"], "schedule": slot_records}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    (out_dir / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    md = format_markdown_summary(summary)
    (out_dir / "summary.md").write_text(md, encoding="utf-8")
    print(f"\nWrote raw files and summary to: {out_dir}")


if __name__ == "__main__":
    main()
