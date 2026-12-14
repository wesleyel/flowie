#!/usr/bin/env python3
"""Reproducible baseline sampling and aggregation for Flowie startup, large-outline scrolling, and input redraw.

Reuses existing harnesses and parsers without modifying production code or docs/dev/benchmarks.json:
  - scripts/bench/record.py      (Markdown step-table & Wikipedia report parsers)
  - scripts/bench/wikipedia.py   (hyperfine cold-process startup/fold harness)
  - flowie-app --bench super_outline (247k-node in-process startup, deep scroll, and editor redraw steps)
  - flowie-debug bench-ui & --headless IPC (AppShell Metal frame-pacing, multi-ratio scroll sweep, plain-prose typing)

Subcommands:
  corpus     Generate deterministic, zero-network synthetic zh/en/probe Markdown outlines in an isolated folder
  sample     Run baseline sampling (all or --focus {startup,scroll,input}) and write raw data + summary.{json,md}
  aggregate  Aggregate an existing raw output directory (or lightweight test fixture) into summary.{json,md}

Examples (run when machine is idle):
  python3 scripts/bench/baseline.py sample
  python3 scripts/bench/baseline.py sample --focus startup --runs 5 --wiki-runs 10
  python3 scripts/bench/baseline.py sample --focus scroll --runs 5
  python3 scripts/bench/baseline.py sample --focus input --runs 5 --typing-chars 24
  python3 scripts/bench/baseline.py aggregate target/bench-data/baselines/latest
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Any


BENCH_DIR = Path(__file__).resolve().parent
ROOT = BENCH_DIR.parent.parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import record as bench_record  # noqa: E402  (reuse existing parsers in scripts/bench/record.py)


MASK64 = (1 << 64) - 1
DEFAULT_SEED = 0x9E37_79B9_7F4A_7C15

EN_VOCAB: tuple[str, ...] = (
    "whale",
    "ocean",
    "history",
    "article",
    "section",
    "theory",
    "system",
    "outline",
    "bridge",
    "signal",
    "memory",
    "layout",
    "index",
    "vector",
    "branch",
    "search",
)

CJK_VOCAB: tuple[str, ...] = (
    "另外",
    "维基百科",
    "大纲",
    "性能",
    "测试",
    "节点",
    "搜索",
    "结构",
    "缓存",
    "算法",
    "索引",
    "渲染",
)

ASCII_TYPING_SEQ = "flowie baseline redraw typing probe 0123456789 "
CJK_TYPING_SEQ = "大纲性能基准输入重绘采样测试节点渲染索引缓存结构"

PROBE_TOP_TAG = "#bench-probe-top"
PROBE_DEEP_TAG = "#bench-probe-deep"


class Words:
    """Deterministic xorshift64 word picker matching `flowie_bench_support::Words`."""

    def __init__(self, seed: int = DEFAULT_SEED) -> None:
        if seed <= 0:
            raise ValueError("seed must be positive")
        self._state = seed & MASK64

    def next_u64(self) -> int:
        x = self._state
        x = (x ^ ((x << 13) & MASK64)) & MASK64
        x = (x ^ (x >> 7)) & MASK64
        x = (x ^ ((x << 17) & MASK64)) & MASK64
        self._state = x
        return x

    def pick(self, vocab: tuple[str, ...], count: int, sep: str) -> str:
        return sep.join(vocab[self.next_u64() % len(vocab)] for _ in range(count))


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def summarize_samples(values: list[float], digits: int = 2) -> dict[str, float | int]:
    """Compute count, median, nearest-rank p95 (matching record.py/wikipedia.py), mean, min, max, stdev."""
    if not values:
        raise ValueError("cannot summarize empty sample list")
    ordered = sorted(float(v) for v in values)
    n = len(ordered)
    p95_idx = math.ceil(0.95 * n) - 1
    return {
        "n": n,
        "median": round(statistics.median(ordered), digits),
        "p95": round(ordered[p95_idx], digits),
        "mean": round(statistics.fmean(ordered), digits),
        "min": round(ordered[0], digits),
        "max": round(ordered[-1], digits),
        "stdev": round(statistics.stdev(ordered), digits) if n >= 2 else 0.0,
    }


# ---------------------------------------------------------------------------
# 1. Deterministic Isolated Synthetic Corpora
# ---------------------------------------------------------------------------


def write_synthetic_markdown(path: Path, lang: str, articles: int, seed: int = DEFAULT_SEED) -> dict[str, Any]:
    """Write a deterministic hierarchical Markdown outline (`1 + articles * 13` nodes; +2 probes for `probe`).

    Structure per article (13 nodes):
      1 article root + 1 lead line + Section 1 (1 + 4 children) + Section 2 (1 + 5 children) = 13 nodes.
    """
    if articles <= 0:
        raise ValueError("articles must be positive")
    if lang not in ("zh", "en", "probe"):
        raise ValueError(f"unsupported synthetic corpus kind: {lang!r}")

    words = Words(seed ^ {"zh": 0x11, "en": 0x22, "probe": 0x33}[lang])
    path.parent.mkdir(parents=True, exist_ok=True)
    root_title = "维基百科" if lang == "zh" else "Wikipedia"
    include_probes = lang == "probe"

    def en_line(count: int) -> str:
        return words.pick(EN_VOCAB, count, " ")

    def zh_line(count: int) -> str:
        return words.pick(CJK_VOCAB, count, "")

    with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, prefix=f".{path.name}.", delete=False) as tmp:
        tmp_path = Path(tmp.name)
        try:
            tmp.write(f"- {root_title}\n")
            if include_probes:
                tmp.write(f"  - Probe top typing anchor {PROBE_TOP_TAG} — deterministic baseline paragraph for keystroke redraw\n")
            for a in range(articles):
                use_zh = True if lang == "zh" else (False if lang == "en" else (a % 2 == 1))
                lead = zh_line(18) if use_zh else en_line(24)
                tmp.write(f"  - Article {a}: {lead}\n")
                tmp.write(f"    - {lead}\n")
                tmp.write(f"    - Section {a}.1\n")
                for k in range(4):
                    body_zh = True if lang == "zh" else (False if lang == "en" else ((a + k) % 3 == 0))
                    body = zh_line(22) if body_zh else en_line(28)
                    if include_probes and k == 3 and a % 7 == 0:
                        body = f"{body} $E = mc^2 + \\alpha_{{{a}}}$"
                    tmp.write(f"      - {body}\n")
                tmp.write(f"    - Section {a}.2\n")
                for k in range(5):
                    item_zh = True if lang == "zh" else (False if lang == "en" else (k % 2 == 1))
                    item = zh_line(14) if item_zh else en_line(16)
                    if include_probes and k == 0 and a % 5 == 0:
                        item = f"[ ] {item} #perf"
                    tmp.write(f"      - {item}\n")
            if include_probes:
                tmp.write(f"  - Probe deep typing anchor {PROBE_DEEP_TAG} — deep viewport baseline paragraph for keystroke redraw\n")
        except Exception:
            tmp_path.unlink(missing_ok=True)
            raise
    tmp_path.replace(path)

    expected_nodes = 1 + articles * 13 + (2 if include_probes else 0)
    return {
        "kind": lang,
        "path": str(path),
        "articles": articles,
        "expected_nodes": expected_nodes,
        "root_rows": 1,
        "bytes": path.stat().st_size,
        "sha256": sha256_file(path),
    }


def generate_corpora(out_dir: Path, wiki_articles: int = 4000, probe_articles: int = 3800, seed: int = DEFAULT_SEED) -> dict[str, Any]:
    """Generate isolated `wiki-zh.md`, `wiki-en.md`, and `probe-outline.md` corpora + `manifest.json`."""
    out_dir = out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    zh = write_synthetic_markdown(out_dir / "wiki-zh.md", "zh", wiki_articles, seed=seed)
    en = write_synthetic_markdown(out_dir / "wiki-en.md", "en", wiki_articles, seed=seed)
    probe = write_synthetic_markdown(out_dir / "probe-outline.md", "probe", probe_articles, seed=seed)
    manifest = {
        "schemaVersion": 1,
        "seed": f"0x{seed:016x}",
        "corpora": {"zh": zh, "en": en, "probe": probe},
    }
    (out_dir / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return manifest


# ---------------------------------------------------------------------------
# 2. Parsing & Multi-Run Aggregation of Existing Harnesses
# ---------------------------------------------------------------------------


def parse_super_outline_run(output: str) -> dict[str, dict[str, float]]:
    """Extract startup, large-outline scroll, and input-redraw metrics from one `super_outline` Markdown table.

    Reuses `record.py` (`parse_md_table`, `ms`, `mb`, `parse_app_run`) and additionally extracts the
    scrolling (`smooth WheelScroll`, `drag-move`) and per-keystroke (`[[`, 1-char `Ctrl+F`) steps that
    `record.py` omits from release dashboard snapshots.
    """
    m, _ = bench_record.parse_md_table(output)
    # Reuse record.py's canonical parser first so any step-label drift is caught in one place.
    app, ext = bench_record.parse_app_run(output)

    db_open = bench_record.ms(m["Workspace::open (load from SQLite)"][0])
    flatten_init = bench_record.ms(m["NodePage::new (flatten + list reset)"][0])
    first_render = bench_record.ms(m["startup first render (sync_heights + HeightMap + List)"][0])
    first_heap_mb = bench_record.mb(m["startup first render (sync_heights + HeightMap + List)"][1])

    startup = {
        "db_open_ms": db_open,
        "flatten_init_ms": flatten_init,
        "first_render_ms": first_render,
        "cold_open_total_ms": app["cold_open"]["total"],
        "first_render_heap_mb": first_heap_mb,
        "warm_render_ms": app["warm_render"]["total"],
        "page_host_sidebar_19k_open_ms": ext["sidebar_19k_open"],
        "page_host_sidebar_19k_warm_ms": ext["sidebar_19k_warm"],
    }

    scroll = {
        "deep_locate_246k_ms": ext["deep_locate_246k"],
        "smooth_wheel_roundtrip_246k_ms": bench_record.ms(
            m["smooth WheelScroll (+180 px down & -180 px up) near row ~246k + renders"][0]
        ),
        "post_expand_drag_hittest_20_events_ms": bench_record.ms(
            m["drag-move 20 pointer events after bulk expand near row ~247k (hit-test)"][0]
        ),
        "post_expand_drag_frame_mid_refinement_ms": bench_record.ms(
            m["drag-move drop indicator frame render near row ~247k (mid-refinement)"][0]
        ),
        "zoom_origin_deep_restore_ms": ext["deep_zoom_out_chain"],
    }

    def search_pair_total(query: str) -> float:
        eng = bench_record.ms(m[f'Ctrl+F set_query("{query}") only'][0])
        ren = bench_record.ms(m[f'Ctrl+F set_query("{query}") render'][0])
        return round(eng + ren, 1)

    input_redraw = {
        "link_open_brackets_ms": bench_record.ms(m['[[ link input("[[") + immediate first draw'][0]),
        "link_key_1_ms": bench_record.ms(m['[[ link input("w") + immediate first draw'][0]),
        "link_key_2_ms": bench_record.ms(m['[[ link input("wh") + immediate first draw'][0]),
        "link_key_full_ms": ext["link_keystroke"],
        "link_async_settle_ms": ext["link_async_settle"],
        "sidebar_19k_typing_ms": ext["sidebar_19k_typing"],
        "inline_query_neighbor_typing_ms": ext["inline_query_typing"],
        "mirror_50_typing_ms": ext["mirror_50_typing"],
        "search_results_typing_ms": app["edit_in_search"]["total"],
        "math_aligned_active_edit_ms": ext["math_aligned_live"],
        "math_aligned_tolerant_edit_ms": ext["math_aligned_tolerant"],
        "ctrl_f_zh_1char_total_ms": search_pair_total("l"),
        "ctrl_f_zh_2char_total_ms": search_pair_total("li"),
        "ctrl_f_zh_full_total_ms": app["cmd_f_zh"]["total"],
        "ctrl_f_en_1char_total_ms": search_pair_total("w"),
        "ctrl_f_en_2char_total_ms": search_pair_total("wh"),
        "ctrl_f_en_full_total_ms": app["cmd_f_en"]["total"],
    }
    return {"startup": startup, "scroll": scroll, "input_redraw": input_redraw}


def aggregate_super_outline_runs(outputs: list[str]) -> dict[str, dict[str, dict[str, float | int]]]:
    if not outputs:
        raise ValueError("expected at least one super_outline run output")
    parsed = [parse_super_outline_run(text) for text in outputs]
    result: dict[str, dict[str, dict[str, float | int]]] = {}
    for domain in ("startup", "scroll", "input_redraw"):
        keys = list(parsed[0][domain].keys())
        result[domain] = {key: summarize_samples([run[domain][key] for run in parsed]) for key in keys}
    return result


def _extract_wall_and_rss_from_hyperfine_entry(entry: dict[str, Any]) -> tuple[list[float], list[float]]:
    """Support both hyperfine 2.x (`measurements[*].time_wall_clock.value`) and 1.x (`times`)."""
    if "measurements" in entry:
        walls_ms = [float(m["time_wall_clock"]["value"]) * 1000.0 for m in entry["measurements"]]
        rss_mib = [
            float(m["memory_peak_resident"]["value"]) / (1024.0 * 1024.0)
            for m in entry["measurements"]
            if "memory_peak_resident" in m and m["memory_peak_resident"] is not None
        ]
        return walls_ms, rss_mib
    if "times" in entry:
        walls_ms = [float(t) * 1000.0 for t in entry["times"]]
        return walls_ms, []
    raise KeyError("unrecognized hyperfine result entry: expected 'measurements' or 'times'")


def aggregate_wikipedia_dir(report_dir: Path) -> dict[str, Any]:
    """Aggregate `wikipedia.py` cold-process output directory (`inputs.json`, `wall-clock.json`, `{zh,en}-phases.json`)."""
    inputs_doc = json.loads((report_dir / "inputs.json").read_text(encoding="utf-8"))
    inputs = inputs_doc["inputs"]
    wall_doc = json.loads((report_dir / "wall-clock.json").read_text(encoding="utf-8"))
    wall_by_lang = {
        (entry.get("name") or entry.get("command", "")): entry for entry in wall_doc.get("results", [])
    }

    # Verify compatibility with record.py when hyperfine 2.x measurements are present.
    has_v2_measurements = all(
        lang in wall_by_lang
        and "measurements" in wall_by_lang[lang]
        and all("memory_peak_resident" in m for m in wall_by_lang[lang]["measurements"])
        for lang in ("zh", "en")
    )
    record_compat = bench_record.parse_wiki_report(report_dir) if has_v2_measurements else None

    by_lang: dict[str, Any] = {}
    for lang in ("zh", "en"):
        if lang not in inputs:
            continue
        info = inputs[lang]
        phases = json.loads((report_dir / f"{lang}-phases.json").read_text(encoding="utf-8"))
        if not phases:
            raise ValueError(f"{lang}-phases.json contains zero measured samples")
        lang_summary: dict[str, Any] = {
            "dataset": Path(info["path"]).name,
            "size_mib": round(int(info["bytes"]) / (1024.0 * 1024.0), 2),
            "nodes": int(info["nodes"]),
            "roots": int(info["root_rows"]),
            "open_ms": summarize_samples([float(r["open_ms"]) for r in phases]),
            "collapse_ms": summarize_samples([float(r["collapse_ms"]) for r in phases]),
            "expand_ms": summarize_samples([float(r["expand_ms"]) for r in phases]),
        }
        if lang in wall_by_lang:
            walls_ms, rss_mib = _extract_wall_and_rss_from_hyperfine_entry(wall_by_lang[lang])
            if walls_ms:
                lang_summary["wall_clock_ms"] = summarize_samples(walls_ms)
            if rss_mib:
                lang_summary["peak_rss_mib"] = summarize_samples(rss_mib)
        if record_compat and lang in record_compat:
            lang_summary["record_py_compat"] = record_compat[lang]
        by_lang[lang] = lang_summary
    if not by_lang:
        raise ValueError(f"no language sections found in {report_dir}")
    return by_lang


def aggregate_bench_ui_runs(reports: list[dict[str, Any]]) -> dict[str, Any]:
    """Aggregate `flowie-debug bench-ui` JSON reports (`seed_ms` + per-scene frame-pacing quantiles)."""
    if not reports:
        raise ValueError("expected at least one bench-ui report")
    node_count = int(reports[0]["node_count"])
    root_count = int(reports[0]["root_count"])
    seed_stats = summarize_samples([float(r["seed_ms"]) for r in reports])

    scene_names: list[str] = [s["scene"] for s in reports[0].get("scenes", [])]
    scenes_out: dict[str, Any] = {}
    for name in scene_names:
        matching = [
            s for r in reports for s in r.get("scenes", []) if s.get("scene") == name
        ]
        if not matching:
            continue
        scenes_out[name] = {
            "frames_per_run": int(matching[0]["frames"]),
            "quad_count": int(round(statistics.median(int(s["quad_count"]) for s in matching))),
            "initial_draw_ms": summarize_samples([float(s["initial_draw_ms"]) for s in matching]),
            "frame_p50_ms": summarize_samples([float(s["p50_ms"]) for s in matching]),
            "frame_p95_ms": summarize_samples([float(s["p95_ms"]) for s in matching]),
            "frame_max_ms": summarize_samples([float(s["max_ms"]) for s in matching]),
            "frame_avg_ms": summarize_samples([float(s["avg_ms"]) for s in matching]),
        }
    return {
        "node_count": node_count,
        "root_count": root_count,
        "seed_ms": seed_stats,
        "scenes": scenes_out,
    }


def aggregate_headless_ipc_jsonl(records: list[dict[str, Any]]) -> dict[str, Any]:
    """Aggregate JSONL events emitted by `flowie-debug --headless` IPC scroll & typing sampler."""
    if not records:
        raise ValueError("expected non-empty headless IPC JSONL records")

    startup_ready = [float(r["ready_ms"]) for r in records if r.get("kind") == "startup_ready"]
    idle_rpc = [float(r["rpc_ms"]) for r in records if r.get("kind") == "idle_settle"]
    idle_baseline_ms = statistics.median(idle_rpc) if idle_rpc else 0.0

    # Scroll events
    ratio_jumps = [r for r in records if r.get("kind") == "scroll_ratio"]
    wheel_bursts = [r for r in records if r.get("kind") == "scroll_wheel"]
    scroll_perfs = [r for r in records if r.get("kind") == "scroll_perf"]

    scroll_out: dict[str, Any] = {}
    if ratio_jumps:
        rpc_vals = [float(r["rpc_ms"]) for r in ratio_jumps]
        net_vals = [max(0.0, float(r.get("net_ms", float(r["rpc_ms"]) - idle_baseline_ms))) for r in ratio_jumps]
        scroll_out["ratio_jump_rpc_ms"] = summarize_samples(rpc_vals)
        scroll_out["ratio_jump_net_over_idle_ms"] = summarize_samples(net_vals)
    if wheel_bursts:
        rpc_vals = [float(r["rpc_ms"]) for r in wheel_bursts]
        net_vals = [max(0.0, float(r.get("net_ms", float(r["rpc_ms"]) - idle_baseline_ms))) for r in wheel_bursts]
        scroll_out["wheel_burst_rpc_ms"] = summarize_samples(rpc_vals)
        scroll_out["wheel_burst_net_over_idle_ms"] = summarize_samples(net_vals)
    if scroll_perfs:
        regions: dict[str, Any] = {}
        seen_regions = list(dict.fromkeys(str(r["region"]) for r in scroll_perfs))
        for reg in seen_regions:
            items = [r for r in scroll_perfs if r.get("region") == reg]
            regions[reg] = {
                "frames_per_sample": int(items[0]["frames"]),
                "quad_count": int(round(statistics.median(int(i["quad_count"]) for i in items))),
                "initial_draw_ms": summarize_samples([float(i["initial_draw_ms"]) for i in items]),
                "draw_p50_ms": summarize_samples([float(i["p50_ms"]) for i in items]),
                "draw_p95_ms": summarize_samples([float(i["p95_ms"]) for i in items]),
                "draw_max_ms": summarize_samples([float(i["max_ms"]) for i in items]),
                "draw_avg_ms": summarize_samples([float(i["avg_ms"]) for i in items]),
            }
        scroll_out["viewport_perf_by_region"] = regions

    # Input redraw events
    keystrokes = [r for r in records if r.get("kind") == "input_keystroke"]
    edit_perfs = [r for r in records if r.get("kind") == "input_active_perf"]

    input_out: dict[str, Any] = {}
    if keystrokes:
        groups = list(dict.fromkeys(f"{r['position']}_{r['script']}" for r in keystrokes))
        by_group: dict[str, Any] = {}
        for grp in groups:
            items = [r for r in keystrokes if f"{r['position']}_{r['script']}" == grp]
            rpc_vals = [float(i["rpc_ms"]) for i in items]
            net_vals = [max(0.0, float(i.get("net_ms", float(i["rpc_ms"]) - idle_baseline_ms))) for i in items]
            by_group[grp] = {
                "rpc_ms": summarize_samples(rpc_vals),
                "net_over_idle_ms": summarize_samples(net_vals),
            }
        input_out["per_keystroke"] = by_group
    if edit_perfs:
        positions = list(dict.fromkeys(str(r["position"]) for r in edit_perfs))
        by_pos: dict[str, Any] = {}
        for pos in positions:
            items = [r for r in edit_perfs if r.get("position") == pos]
            by_pos[pos] = {
                "frames_per_sample": int(items[0]["frames"]),
                "quad_count": int(round(statistics.median(int(i["quad_count"]) for i in items))),
                "draw_p50_ms": summarize_samples([float(i["p50_ms"]) for i in items]),
                "draw_p95_ms": summarize_samples([float(i["p95_ms"]) for i in items]),
                "draw_max_ms": summarize_samples([float(i["max_ms"]) for i in items]),
                "draw_avg_ms": summarize_samples([float(i["avg_ms"]) for i in items]),
            }
        input_out["active_caret_perf"] = by_pos

    meta_rows = [r for r in records if r.get("kind") == "session_meta"]
    out: dict[str, Any] = {
        "idle_settle_rpc_ms": summarize_samples(idle_rpc) if idle_rpc else None,
        "startup_ready_ms": summarize_samples(startup_ready) if startup_ready else None,
        "scroll": scroll_out,
        "input_redraw": input_out,
    }
    if meta_rows:
        out["meta"] = meta_rows[-1]
    return out


def aggregate_raw_directory(raw_root: Path) -> dict[str, Any]:
    """Discover raw outputs under `raw_root` (or `raw_root/raw`) and build the unified baseline summary."""
    raw_dir = (raw_root / "raw") if (raw_root / "raw").is_dir() else raw_root
    if not raw_dir.is_dir():
        raise FileNotFoundError(f"missing raw benchmark directory: {raw_root}")

    env_path = raw_root / "environment.json"
    if not env_path.is_file():
        env_path = raw_dir / "environment.json"
    environment = (
        json.loads(env_path.read_text(encoding="utf-8"))
        if env_path.is_file()
        else {"platform": platform.platform(), "machine": platform.machine()}
    )

    startup_sec: dict[str, Any] = {}
    scroll_sec: dict[str, Any] = {}
    input_sec: dict[str, Any] = {}
    sources: list[str] = []

    # 1. super_outline runs
    so_dir = raw_dir / "super_outline"
    so_files = sorted(so_dir.glob("*.md")) if so_dir.is_dir() else []
    if so_files:
        so_agg = aggregate_super_outline_runs([p.read_text(encoding="utf-8") for p in so_files])
        startup_sec["super_outline"] = so_agg["startup"]
        scroll_sec["super_outline"] = so_agg["scroll"]
        input_sec["super_outline"] = so_agg["input_redraw"]
        sources.append(f"super_outline ({len(so_files)} runs)")

    # 2. wikipedia.py cold-process report dir
    wiki_base = raw_dir / "wikipedia"
    wiki_dir: Path | None = None
    if (wiki_base / "inputs.json").is_file():
        wiki_dir = wiki_base
    elif wiki_base.is_dir():
        candidates = sorted(p for p in wiki_base.iterdir() if p.is_dir() and (p / "inputs.json").is_file())
        if candidates:
            wiki_dir = candidates[-1]
    if wiki_dir is not None:
        startup_sec["cold_process_wikipedia"] = aggregate_wikipedia_dir(wiki_dir)
        sources.append(f"wikipedia ({wiki_dir.name})")

    # 3. flowie-debug bench-ui JSON reports
    bui_dir = raw_dir / "bench_ui"
    bui_files = sorted(bui_dir.glob("*.json")) if bui_dir.is_dir() else []
    if bui_files:
        bui_agg = aggregate_bench_ui_runs([json.loads(p.read_text(encoding="utf-8")) for p in bui_files])
        startup_sec["headless_bench_ui"] = {
            "node_count": bui_agg["node_count"],
            "root_count": bui_agg["root_count"],
            "seed_ms": bui_agg["seed_ms"],
            "initial_draw_sidebar_closed_ms": bui_agg["scenes"].get("outline_sidebar_closed", {}).get("initial_draw_ms"),
            "initial_draw_sidebar_open_ms": bui_agg["scenes"].get("outline_sidebar_open", {}).get("initial_draw_ms"),
        }
        scroll_sec["headless_bench_ui_scenes"] = bui_agg["scenes"]
        sources.append(f"bench_ui ({len(bui_files)} runs)")

    # 4. flowie-debug --headless IPC JSONL records
    ipc_dir = raw_dir / "headless_ipc"
    ipc_files = sorted(ipc_dir.glob("*.jsonl")) if ipc_dir.is_dir() else []
    if ipc_files:
        records = [
            json.loads(line)
            for p in ipc_files
            for line in p.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        ipc_agg = aggregate_headless_ipc_jsonl(records)
        if ipc_agg.get("startup_ready_ms") is not None:
            startup_sec["headless_ipc_daemon"] = {
                "startup_ready_ms": ipc_agg["startup_ready_ms"],
                "idle_settle_rpc_ms": ipc_agg["idle_settle_rpc_ms"],
                "meta": ipc_agg.get("meta"),
            }
        if ipc_agg["scroll"]:
            scroll_sec["headless_ipc"] = ipc_agg["scroll"]
        if ipc_agg["input_redraw"]:
            input_sec["headless_ipc"] = ipc_agg["input_redraw"]
        sources.append(f"headless_ipc ({len(records)} events)")

    if not sources:
        raise ValueError(f"no recognized raw benchmark files found under {raw_dir}")

    return {
        "schemaVersion": 1,
        "generatedAt": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "sources": sources,
        "environment": environment,
        "startup": startup_sec,
        "scroll": scroll_sec,
        "input_redraw": input_sec,
    }


def render_summary_markdown(summary: dict[str, Any]) -> str:
    """Format aggregated baseline summary into human-readable Markdown tables."""
    lines: list[str] = [
        "# Flowie Baseline Sampling Summary",
        "",
        f"- **Sources**: {', '.join(summary.get('sources', []))}",
        f"- **Generated (UTC)**: `{summary.get('generatedAt', '')}`",
    ]
    env = summary.get("environment") or {}
    if env.get("git"):
        lines.append(f"- **Commit**: `{env['git']}`")
    if env.get("platform"):
        lines.append(f"- **Platform**: `{env['platform']}` (`{env.get('machine', '')}`)")
    lines.append("")

    def fmt_row(label: str, stats: dict[str, Any] | None, unit: str = "ms", extra: str = "") -> str | None:
        if not isinstance(stats, dict) or "median" not in stats:
            return None
        rng = f"{stats['min']:.2f}..{stats['max']:.2f}"
        return (
            f"| {label} | {stats['n']} | {stats['median']:.2f} {unit} | "
            f"{stats['p95']:.2f} {unit} | {stats['mean']:.2f} {unit} | {rng} | {extra} |"
        )

    def table_header() -> list[str]:
        return [
            "| Metric | n | Median | P95 | Mean | Min..Max | Notes |",
            "|---|---:|---:|---:|---:|---:|---|",
        ]

    # 1. Startup
    lines.append("## 1. Startup (`启动`)")
    lines.append("")
    st_rows: list[str] = []
    st = summary.get("startup", {})
    if "super_outline" in st:
        so = st["super_outline"]
        heap_note = ""
        if "first_render_heap_mb" in so:
            heap_note = f"{so['first_render_heap_mb']['median']:.1f} MB live heap"
        for key, label in (
            ("db_open_ms", "`super_outline`: `Workspace::open` (SQLite load)"),
            ("flatten_init_ms", "`super_outline`: `NodePage::new` (flatten + list reset)"),
            ("first_render_ms", "`super_outline`: startup first render (`HeightMap` + `List`)"),
            ("cold_open_total_ms", "`super_outline`: cold open total (DB + flatten + 1st render)"),
            ("warm_render_ms", "`super_outline`: warm render (clean heights)"),
            ("page_host_sidebar_19k_open_ms", "`super_outline`: `PageHost` + 19k sidebar open + render"),
            ("page_host_sidebar_19k_warm_ms", "`super_outline`: `PageHost` + 19k sidebar warm render"),
        ):
            note = heap_note if key in ("first_render_ms", "cold_open_total_ms") else ""
            row = fmt_row(label, so.get(key), "ms", note)
            if row:
                st_rows.append(row)
    if "cold_process_wikipedia" in st:
        for lang, ldata in st["cold_process_wikipedia"].items():
            meta_note = f"{ldata['nodes']} nodes ({ldata['size_mib']} MiB)"
            row = fmt_row(f"`wikipedia` ({lang}): cold process first draw (`open_ms`)", ldata.get("open_ms"), "ms", meta_note)
            if row:
                st_rows.append(row)
            if "wall_clock_ms" in ldata:
                rss_note = ""
                if "peak_rss_mib" in ldata:
                    rss_note = f"peak RSS {ldata['peak_rss_mib']['median']:.1f} MiB"
                row_w = fmt_row(f"`wikipedia` ({lang}): process wall clock", ldata.get("wall_clock_ms"), "ms", rss_note)
                if row_w:
                    st_rows.append(row_w)
    if "headless_bench_ui" in st:
        bui = st["headless_bench_ui"]
        note = f"{bui.get('node_count', 0)} nodes"
        for key, label in (
            ("seed_ms", "`bench-ui`: synthetic tree seed + expand"),
            ("initial_draw_sidebar_closed_ms", "`bench-ui`: `AppShell` Metal initial draw (sidebar closed)"),
            ("initial_draw_sidebar_open_ms", "`bench-ui`: `AppShell` Metal initial draw (sidebar open)"),
        ):
            row = fmt_row(label, bui.get(key), "ms", note)
            if row:
                st_rows.append(row)
    if "headless_ipc_daemon" in st:
        daemon = st["headless_ipc_daemon"]
        meta = daemon.get("meta") or {}
        note = f"{meta.get('nodes', '?')} nodes" if meta else ""
        row = fmt_row("`flowie-debug --headless`: process spawn -> settled ready", daemon.get("startup_ready_ms"), "ms", note)
        if row:
            st_rows.append(row)
    if st_rows:
        lines.extend(table_header())
        lines.extend(st_rows)
    else:
        lines.append("_No startup samples in this directory._")
    lines.append("")

    # 2. Large-Outline Scrolling
    lines.append("## 2. Large-Outline Scrolling (`长大纲滚动`)")
    lines.append("")
    sc_rows: list[str] = []
    sc = summary.get("scroll", {})
    if "super_outline" in sc:
        so = sc["super_outline"]
        for key, label in (
            ("deep_locate_246k_ms", "`super_outline`: `open_and_locate` deep row ~246k + render"),
            ("smooth_wheel_roundtrip_246k_ms", "`super_outline`: smooth `WheelScroll` (+180/-180 px) @ ~246k"),
            ("post_expand_drag_hittest_20_events_ms", "`super_outline`: 20 drag-move hit-tests post-expand @ ~247k"),
            ("post_expand_drag_frame_mid_refinement_ms", "`super_outline`: drop-indicator frame render mid-refinement"),
            ("zoom_origin_deep_restore_ms", "`super_outline`: 2-level `ZoomOrigin` deep scroll restore"),
        ):
            row = fmt_row(label, so.get(key), "ms")
            if row:
                sc_rows.append(row)
    if "headless_ipc" in sc:
        hipc = sc["headless_ipc"]
        for key, label, note in (
            ("ratio_jump_rpc_ms", "`headless-ipc`: ratio scroll jump (`0..0.98`, RPC + settle)", "includes socket settle"),
            ("ratio_jump_net_over_idle_ms", "`headless-ipc`: ratio scroll jump (net over idle settle)", "idle-subtracted"),
            ("wheel_burst_rpc_ms", "`headless-ipc`: smooth wheel burst (`±640 px`, RPC + drain)", "drains 30Hz wheel loop"),
            ("wheel_burst_net_over_idle_ms", "`headless-ipc`: smooth wheel burst (net over idle settle)", "idle-subtracted"),
        ):
            row = fmt_row(label, hipc.get(key), "ms", note)
            if row:
                sc_rows.append(row)
        for reg, rdata in hipc.get("viewport_perf_by_region", {}).items():
            qnote = f"{rdata['quad_count']} quads ({rdata['frames_per_sample']} frames)"
            row50 = fmt_row(f"`headless-ipc` `shot.perf` ({reg}): frame p50", rdata.get("draw_p50_ms"), "ms", qnote)
            row95 = fmt_row(f"`headless-ipc` `shot.perf` ({reg}): frame p95", rdata.get("draw_p95_ms"), "ms", qnote)
            if row50:
                sc_rows.append(row50)
            if row95:
                sc_rows.append(row95)
    if "headless_bench_ui_scenes" in sc:
        for sname, sdata in sc["headless_bench_ui_scenes"].items():
            qnote = f"{sdata['quad_count']} quads ({sdata['frames_per_run']} frames/run)"
            row50 = fmt_row(f"`bench-ui` ({sname}): steady frame p50", sdata.get("frame_p50_ms"), "ms", qnote)
            row95 = fmt_row(f"`bench-ui` ({sname}): steady frame p95", sdata.get("frame_p95_ms"), "ms", qnote)
            if row50:
                sc_rows.append(row50)
            if row95:
                sc_rows.append(row95)
    if sc_rows:
        lines.extend(table_header())
        lines.extend(sc_rows)
    else:
        lines.append("_No scroll samples in this directory._")
    lines.append("")

    # 3. Input Redraw
    lines.append("## 3. Input Redraw (`输入重绘`)")
    lines.append("")
    in_rows: list[str] = []
    inp = summary.get("input_redraw", {})
    if "super_outline" in inp:
        so = inp["super_outline"]
        for key, label in (
            ("link_open_brackets_ms", '`super_outline`: `[[` link trigger (`"[["` + 1st draw)'),
            ("link_key_1_ms", '`super_outline`: `[[` link 1st char (`"w"` + 1st draw)'),
            ("link_key_2_ms", '`super_outline`: `[[` link 2nd char (`"wh"` + 1st draw)'),
            ("link_key_full_ms", '`super_outline`: `[[` link token (`"whale"` + 1st draw)'),
            ("link_async_settle_ms", '`super_outline`: `[[` link async `QuickFind` settle + draw'),
            ("sidebar_19k_typing_ms", "`super_outline`: typing with ~19k virtualized sidebar open + draw"),
            ("inline_query_neighbor_typing_ms", "`super_outline`: typing beside visible `{{query whale}}` + draw"),
            ("mirror_50_typing_ms", "`super_outline`: typing in bullet with 50 mirrors + draw"),
            ("search_results_typing_ms", "`super_outline`: typing inside active search results + draw"),
            ("math_aligned_active_edit_ms", "`super_outline`: 7-line `aligned` LaTeX active edit + live preview"),
            ("math_aligned_tolerant_edit_ms", "`super_outline`: 7-line `aligned` LaTeX malformed edit + repair preview"),
            ("ctrl_f_zh_1char_total_ms", '`super_outline`: `Ctrl+F` 1-char filter (`"l"`) engine + draw'),
            ("ctrl_f_zh_2char_total_ms", '`super_outline`: `Ctrl+F` 2-char filter (`"li"`) engine + draw'),
            ("ctrl_f_zh_full_total_ms", '`super_outline`: `Ctrl+F` CJK filter (`"另外"`) engine + draw'),
            ("ctrl_f_en_1char_total_ms", '`super_outline`: `Ctrl+F` 1-char filter (`"w"`) engine + draw'),
            ("ctrl_f_en_2char_total_ms", '`super_outline`: `Ctrl+F` 2-char filter (`"wh"`) engine + draw'),
            ("ctrl_f_en_full_total_ms", '`super_outline`: `Ctrl+F` EN filter (`"whale"`) engine + draw'),
        ):
            row = fmt_row(label, so.get(key), "ms")
            if row:
                in_rows.append(row)
    if "headless_ipc" in inp:
        hipc = inp["headless_ipc"]
        for grp, gdata in hipc.get("per_keystroke", {}).items():
            row_rpc = fmt_row(f"`headless-ipc` plain typing ({grp}): per-char RPC + settle", gdata.get("rpc_ms"), "ms")
            row_net = fmt_row(
                f"`headless-ipc` plain typing ({grp}): per-char net over idle",
                gdata.get("net_over_idle_ms"),
                "ms",
                "idle-subtracted",
            )
            if row_rpc:
                in_rows.append(row_rpc)
            if row_net:
                in_rows.append(row_net)
        for pos, pdata in hipc.get("active_caret_perf", {}).items():
            qnote = f"{pdata['quad_count']} quads ({pdata['frames_per_sample']} frames)"
            row50 = fmt_row(f"`headless-ipc` active caret `shot.perf` ({pos}): frame p50", pdata.get("draw_p50_ms"), "ms", qnote)
            row95 = fmt_row(f"`headless-ipc` active caret `shot.perf` ({pos}): frame p95", pdata.get("draw_p95_ms"), "ms", qnote)
            if row50:
                in_rows.append(row50)
            if row95:
                in_rows.append(row95)
    if in_rows:
        lines.extend(table_header())
        lines.extend(in_rows)
    else:
        lines.append("_No input-redraw samples in this directory._")
    lines.append("")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# 3. Headless IPC Unix-Socket Driver (`flowie-debug --headless`)
# ---------------------------------------------------------------------------


class HeadlessIpcClient:
    """Persistent JSON-line Unix-domain-socket client matching `crates/flowie-app/src/agent/runtime.rs`."""

    def __init__(self, socket_path: Path, timeout_s: float = 60.0) -> None:
        self.socket_path = socket_path
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            self._sock.settimeout(timeout_s)
            self._sock.connect(str(socket_path))
            self._reader = self._sock.makefile("r", encoding="utf-8")
        except Exception:
            self._sock.close()
            raise
        self._next_id = 1

    @classmethod
    def connect_with_retry(
        cls,
        socket_path: Path,
        *,
        wait_timeout_s: float = 60.0,
        rpc_timeout_s: float = 60.0,
        proc: subprocess.Popen[str] | None = None,
    ) -> HeadlessIpcClient:
        """Wait for the owner process to finish `bind()` + `listen()` on `socket_path`."""
        deadline = time.perf_counter() + wait_timeout_s
        while True:
            if proc is not None and proc.poll() is not None:
                stderr = proc.stderr.read() if proc.stderr else ""
                raise RuntimeError(f"flowie-debug --headless exited early ({proc.returncode}): {stderr}")
            if socket_path.exists():
                try:
                    return cls(socket_path, timeout_s=rpc_timeout_s)
                except (FileNotFoundError, ConnectionRefusedError):
                    pass
            if time.perf_counter() >= deadline:
                raise TimeoutError(f"timed out waiting for headless socket {socket_path}")
            time.sleep(0.005)

    def close(self) -> None:
        try:
            self._reader.close()
        finally:
            self._sock.close()

    def __enter__(self) -> HeadlessIpcClient:
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def call(self, method: str, params: dict[str, Any] | None = None) -> tuple[str, float]:
        req_id = self._next_id
        self._next_id += 1
        payload = json.dumps({"id": req_id, "method": method, "params": params or {}}, ensure_ascii=False) + "\n"
        t0 = time.perf_counter()
        self._sock.sendall(payload.encode("utf-8"))
        line = self._reader.readline()
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        if not line:
            raise RuntimeError(f"headless IPC closed unexpectedly during {method}")
        resp = json.loads(line)
        if "error" in resp and resp["error"] is not None:
            raise RuntimeError(f"headless IPC {method} failed: {resp['error']}")
        if "result" not in resp:
            raise RuntimeError(f"malformed headless IPC reply for {method}: {resp!r}")
        return str(resp["result"]), elapsed_ms


def extract_first_bullet_id(search_output: str) -> str:
    m = re.search(r"\[id:([0-9a-fA-F-]+)", search_output)
    if not m:
        raise ValueError(f"could not find `[id:...]` in search response: {search_output!r}")
    return m.group(1)


def drive_headless_ipc_session(
    client: HeadlessIpcClient,
    *,
    focus: str,
    spawn_perf_counter: float | None = None,
    startup_ready_ms: float | None = None,
    idle_samples: int = 8,
    scroll_sweeps: int = 2,
    perf_frames: int = 25,
    typing_chars: int = 20,
) -> list[dict[str, Any]]:
    """Run deterministic scroll & plain-typing probes over an active `HeadlessIpcClient` connection."""
    events: list[dict[str, Any]] = []
    state_raw, state_rpc_ms = client.call("shot.state", {})
    if startup_ready_ms is None and spawn_perf_counter is not None:
        startup_ready_ms = (time.perf_counter() - spawn_perf_counter) * 1000.0
    state = json.loads(state_raw)
    if startup_ready_ms is not None:
        events.append({"kind": "startup_ready", "ready_ms": round(startup_ready_ms, 3)})
    events.append(
        {
            "kind": "session_meta",
            "nodes": int(state.get("nodes", 0)),
            "roots": int(state.get("roots", 0)),
            "display_rows": int(state.get("display_rows", 0)),
            "route": state.get("route"),
            "initial_state_rpc_ms": round(state_rpc_ms, 3),
        }
    )

    # Warm up socket + settle_window twice, then sample idle_settle baseline.
    for _ in range(2):
        client.call("shot.idle", {})
    idle_vals: list[float] = []
    for i in range(max(2, idle_samples)):
        _, dt_ms = client.call("shot.idle", {})
        idle_vals.append(dt_ms)
        events.append({"kind": "idle_settle", "index": i, "rpc_ms": round(dt_ms, 3)})
    idle_med = statistics.median(idle_vals)

    if focus in ("all", "scroll"):
        ratios = (0.25, 0.50, 0.75, 0.98, 0.0)
        for sweep in range(max(1, scroll_sweeps)):
            for ratio in ratios:
                _, dt_ms = client.call("shot.scroll", {"ratio": ratio, "drag": True})
                events.append(
                    {
                        "kind": "scroll_ratio",
                        "sweep": sweep,
                        "ratio": ratio,
                        "rpc_ms": round(dt_ms, 3),
                        "net_ms": round(max(0.0, dt_ms - idle_med), 3),
                    }
                )

        for region, ratio, sidebar in (
            ("top_sidebar_closed", 0.0, False),
            ("mid_sidebar_closed", 0.50, False),
            ("deep_sidebar_closed", 0.98, False),
            ("deep_sidebar_open", 0.98, True),
        ):
            client.call("shot.sidebar", {"open": sidebar})
            client.call("shot.scroll", {"ratio": ratio, "drag": True})
            perf_raw, _ = client.call("shot.perf", {"frames": perf_frames})
            stats = json.loads(perf_raw)["stats"]
            events.append({"kind": "scroll_perf", "region": region, **stats})
            for dy in (640.0, -640.0):
                _, w_ms = client.call("shot.wheel", {"dy": dy})
                events.append(
                    {
                        "kind": "scroll_wheel",
                        "region": region,
                        "dy": dy,
                        "rpc_ms": round(w_ms, 3),
                        "net_ms": round(max(0.0, w_ms - idle_med), 3),
                    }
                )
        client.call("shot.sidebar", {"open": False})
        client.call("shot.scroll", {"ratio": 0.0, "drag": True})

    if focus in ("all", "input") and typing_chars > 0:
        top_hit, _ = client.call("search", {"query": PROBE_TOP_TAG, "limit": 5})
        deep_hit, _ = client.call("search", {"query": PROBE_DEEP_TAG, "limit": 5})
        probes = [("top", extract_first_bullet_id(top_hit)), ("deep", extract_first_bullet_id(deep_hit))]

        for position, bullet_id in probes:
            client.call("shot.scroll", {"id": bullet_id})
            client.call("shot.caret", {"id": bullet_id})
            perf_raw, _ = client.call("shot.perf", {"frames": perf_frames})
            stats = json.loads(perf_raw)["stats"]
            events.append({"kind": "input_active_perf", "position": position, **stats})

            ascii_typed = "".join(ASCII_TYPING_SEQ[i % len(ASCII_TYPING_SEQ)] for i in range(typing_chars))
            for idx, ch in enumerate(ascii_typed):
                _, dt_ms = client.call("shot.type", {"text": ch})
                events.append(
                    {
                        "kind": "input_keystroke",
                        "position": position,
                        "script": "ascii",
                        "index": idx,
                        "rpc_ms": round(dt_ms, 3),
                        "net_ms": round(max(0.0, dt_ms - idle_med), 3),
                    }
                )

            cjk_typed = "".join(CJK_TYPING_SEQ[i % len(CJK_TYPING_SEQ)] for i in range(typing_chars))
            for idx, ch in enumerate(cjk_typed):
                _, dt_ms = client.call("shot.type", {"text": ch})
                events.append(
                    {
                        "kind": "input_keystroke",
                        "position": position,
                        "script": "cjk",
                        "index": idx,
                        "rpc_ms": round(dt_ms, 3),
                        "net_ms": round(max(0.0, dt_ms - idle_med), 3),
                    }
                )

            read_back, _ = client.call("read", {"id": bullet_id, "depth": 1})
            if ascii_typed.strip() and ascii_typed[: min(6, len(ascii_typed))] not in read_back:
                raise RuntimeError(f"typed ASCII probe did not persist on {position} bullet {bullet_id}")
            if cjk_typed[: min(2, len(cjk_typed))] not in read_back:
                raise RuntimeError(f"typed CJK probe did not persist on {position} bullet {bullet_id}")

    return events


# ---------------------------------------------------------------------------
# 4. Binary Discovery / Build & Sampling Orchestrator (`sample`)
# ---------------------------------------------------------------------------


def cargo_build_executable(cargo_args: list[str], target_name: str) -> Path:
    cmd = ["cargo", "build", "--release", "--locked", *cargo_args, "--message-format=json-render-diagnostics"]
    print(f"[bench-baseline] $ {' '.join(cmd)}", flush=True)
    proc = subprocess.run(cmd, cwd=ROOT, text=True, stdout=subprocess.PIPE, check=True)
    for line in proc.stdout.splitlines():
        artifact = json.loads(line)
        if (
            artifact.get("reason") == "compiler-artifact"
            and artifact.get("target", {}).get("name") == target_name
            and artifact.get("executable")
        ):
            return Path(artifact["executable"])
    raise RuntimeError(f"Cargo did not report executable for target {target_name!r}")


def collect_environment_metadata() -> dict[str, Any]:
    def try_out(cmd: list[str]) -> str:
        try:
            return subprocess.run(cmd, cwd=ROOT, text=True, capture_output=True, check=True).stdout.strip()
        except Exception:
            return ""

    return {
        "git": try_out(["git", "rev-parse", "--short", "HEAD"]),
        "rustc": try_out(["rustc", "-V"]),
        "hyperfine": try_out(["hyperfine", "--version"]) if shutil.which("hyperfine") else None,
        "python": sys.version.split()[0],
        "platform": platform.platform(),
        "machine": platform.machine(),
    }


def run_fallback_wikipedia_direct(
    super_outline_exe: Path,
    zh_md: Path,
    en_md: Path,
    runs: int,
    warmup: int,
    out_dir: Path,
) -> Path:
    """Fallback when `hyperfine` is unavailable: run `super_outline wikipedia prepare|run` directly."""
    report = out_dir / "direct"
    report.mkdir(parents=True, exist_ok=True)
    metadata: dict[str, Any] = {
        **collect_environment_metadata(),
        "runs": runs,
        "warmup": warmup,
        "inputs": {},
    }
    wall_results: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="flowie-wiki-direct-") as tmp:
        work = Path(tmp)
        for lang, md_path in (("zh", zh_md), ("en", en_md)):
            db_path = work / f"{lang}.sqlite"
            samples_path = work / f"{lang}.jsonl"
            prep = subprocess.run(
                [str(super_outline_exe), "wikipedia", "prepare", str(md_path), str(db_path)],
                cwd=work,
                text=True,
                stdout=subprocess.PIPE,
                check=True,
            )
            metadata["inputs"][lang] = {
                "path": str(md_path),
                "bytes": md_path.stat().st_size,
                "sha256": sha256_file(md_path),
                **json.loads(prep.stdout),
            }
            times_s: list[float] = []
            for idx in range(warmup + runs):
                t0 = time.perf_counter()
                subprocess.run(
                    [str(super_outline_exe), "wikipedia", "run", str(db_path), str(samples_path)],
                    cwd=work,
                    check=True,
                )
                elapsed = time.perf_counter() - t0
                if idx >= warmup:
                    times_s.append(elapsed)
            all_rows = [json.loads(line) for line in samples_path.read_text(encoding="utf-8").splitlines() if line.strip()]
            measured = all_rows[warmup:]
            (report / f"{lang}-phases.json").write_text(json.dumps(measured, indent=2) + "\n", encoding="utf-8")
            wall_results.append({"name": lang, "times": times_s})

    (report / "inputs.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (report / "wall-clock.json").write_text(json.dumps({"results": wall_results}, indent=2) + "\n", encoding="utf-8")
    return report


def run_headless_process_sampling(
    flowie_debug_exe: Path,
    super_outline_exe: Path,
    probe_md: Path,
    *,
    focus: str,
    perf_frames: int,
    scroll_sweeps: int,
    typing_chars: int,
) -> list[dict[str, Any]]:
    """Prepare an isolated SQLite DB from `probe_md`, spawn `flowie-debug --headless`, and sample over AF_UNIX."""
    if os.name != "posix" or not hasattr(socket, "AF_UNIX"):
        raise RuntimeError("flowie-debug --headless socket driver requires POSIX AF_UNIX support")

    sock_path = Path("/tmp") / f"flw-b-{os.getpid()}-{secrets.token_hex(4)}.sock"
    lock_path = sock_path.with_suffix(".lock")
    with tempfile.TemporaryDirectory(prefix="flowie-bench-isolated-") as tmp:
        iso_dir = Path(tmp)
        db_path = iso_dir / "probe.sqlite"
        settings_path = iso_dir / "settings.json"
        settings_path.write_text(
            json.dumps(
                {
                    "agent": "read-write",
                    "sidebar_open": False,
                    "whats_new_after_updates": False,
                    "theme": "light",
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        subprocess.run(
            [str(super_outline_exe), "wikipedia", "prepare", str(probe_md), str(db_path)],
            cwd=iso_dir,
            stdout=subprocess.PIPE,
            text=True,
            check=True,
        )

        env = {
            **os.environ,
            "FLOWIE_DB": str(db_path),
            "FLOWIE_SHOT_SOCKET": str(sock_path),
            "FLOWIE_SHOT_CHROME": "0",
            "FLOWIE_SHOT_SCALE": "2.0",
            "FLOWIE_WINDOW_SIZE": "1280x800",
        }
        t_spawn = time.perf_counter()
        proc = subprocess.Popen(
            [str(flowie_debug_exe), "--headless"],
            cwd=iso_dir,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            with HeadlessIpcClient.connect_with_retry(
                sock_path,
                wait_timeout_s=60.0,
                rpc_timeout_s=60.0,
                proc=proc,
            ) as client:
                events = drive_headless_ipc_session(
                    client,
                    focus=focus,
                    spawn_perf_counter=t_spawn,
                    scroll_sweeps=scroll_sweeps,
                    perf_frames=perf_frames,
                    typing_chars=typing_chars,
                )
                client.call("shot.quit", {})
            proc.wait(timeout=15.0)
            return events
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5.0)
            sock_path.unlink(missing_ok=True)
            lock_path.unlink(missing_ok=True)


def build_execution_plan(args: argparse.Namespace, report_dir: Path, corpora_dir: Path) -> list[str]:
    """Human-readable list of commands that `sample` will run when not in `--dry-run` mode."""
    plan: list[str] = [
        f"# Output directory: {report_dir}",
        f"# Isolated synthetic corpora directory: {corpora_dir}",
    ]
    if not args.skip_super_outline:
        if not args.super_outline_bin:
            plan.append(
                "cargo build --release --locked --no-default-features -p flowie-app --bench super_outline --message-format=json-render-diagnostics"
            )
        so_bin = str(args.super_outline_bin or "<super_outline_exe>")
        plan.append(
            f"FLOWIE_BENCH_ARTICLES={args.articles} {so_bin}  # x{args.warmup} warmup + x{args.runs} measured runs"
        )
    elif not args.skip_headless and not args.super_outline_bin:
        # flowie-debug --headless uses `super_outline wikipedia prepare` to build the isolated SQLite fixture.
        plan.append(
            "cargo build --release --locked --no-default-features -p flowie-app --bench super_outline --message-format=json-render-diagnostics"
        )
    if args.focus in ("all", "startup") and not args.skip_wiki:
        zh = args.zh or (corpora_dir / "wiki-zh.md")
        en = args.en or (corpora_dir / "wiki-en.md")
        plan.append(
            f"{sys.executable} scripts/bench/wikipedia.py {zh} {en} --warmup {args.wiki_warmup} --runs {args.wiki_runs} --out {report_dir / 'raw/wikipedia'}"
        )
    if not args.skip_headless:
        if not args.flowie_debug_bin:
            plan.append("cargo build --release --locked -p flowie-debug --message-format=json-render-diagnostics")
        fd_bin = str(args.flowie_debug_bin or "<flowie-debug_exe>")
        if args.focus in ("all", "startup", "scroll"):
            plan.append(
                f"{fd_bin} bench-ui --nodes {args.headless_nodes} --frames {args.frames} --out {report_dir / 'raw/bench_ui/run-XX.json'}  # x{args.headless_runs} runs"
            )
        plan.append(
            f"FLOWIE_DB=<isolated_tmp>/probe.sqlite FLOWIE_SHOT_SOCKET=/tmp/flw-b-<id>.sock {fd_bin} --headless  "
            f"# IPC focus={args.focus}, sweeps={args.scroll_sweeps}, frames={args.frames}, typing_chars={args.typing_chars}"
        )
    plan.append(f"{sys.executable} scripts/bench/baseline.py aggregate {report_dir}")
    return plan


def cmd_corpus(args: argparse.Namespace) -> int:
    manifest = generate_corpora(
        args.out,
        wiki_articles=args.wiki_articles,
        probe_articles=args.probe_articles,
        seed=args.seed,
    )
    print(json.dumps(manifest, ensure_ascii=False, indent=2))
    return 0


def cmd_aggregate(args: argparse.Namespace) -> int:
    raw_root = args.dir.resolve()
    summary = aggregate_raw_directory(raw_root)
    md_text = render_summary_markdown(summary)

    out_json = (args.out_json or (raw_root / "summary.json")).resolve()
    out_md = (args.out_md or (raw_root / "summary.md")).resolve()
    out_json.parent.mkdir(parents=True, exist_ok=True)
    out_md.parent.mkdir(parents=True, exist_ok=True)
    out_json.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    out_md.write_text(md_text + "\n", encoding="utf-8")
    print(f"[bench-baseline] wrote {out_json}")
    print(f"[bench-baseline] wrote {out_md}")
    if args.print_md:
        print("\n" + md_text)
    return 0


def cmd_sample(args: argparse.Namespace) -> int:
    if args.runs < 1 or args.warmup < 0:
        raise SystemExit("--runs must be >= 1 and --warmup must be >= 0")
    if args.wiki_runs < 2 or args.wiki_warmup < 0:
        raise SystemExit("--wiki-runs must be >= 2 and --wiki-warmup must be >= 0")

    stamp = args.tag or dt.datetime.now().strftime("%Y%m%d-%H%M%S")
    report_dir = (args.out / stamp).resolve()
    corpora_dir = (args.corpora_dir or (ROOT / "target/bench-data/baseline-corpora")).resolve()

    if args.dry_run:
        for line in build_execution_plan(args, report_dir, corpora_dir):
            print(line)
        return 0

    raw_dir = report_dir / "raw"
    raw_dir.mkdir(parents=True, exist_ok=True)
    env_meta = {
        **collect_environment_metadata(),
        "focus": args.focus,
        "articles": args.articles,
        "runs": args.runs,
        "warmup": args.warmup,
        "wiki_runs": args.wiki_runs,
        "wiki_warmup": args.wiki_warmup,
        "headless_nodes": args.headless_nodes,
        "frames": args.frames,
        "typing_chars": args.typing_chars,
    }
    (report_dir / "environment.json").write_text(json.dumps(env_meta, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    need_corpora = (
        (args.focus in ("all", "startup") and not args.skip_wiki and (not args.zh or not args.en))
        or (not args.skip_headless)
    )
    manifest = (
        generate_corpora(corpora_dir, wiki_articles=args.wiki_articles, probe_articles=args.probe_articles)
        if need_corpora
        else None
    )

    # 1. Build (& optionally run) super_outline; also needed for `wikipedia prepare` when headless IPC runs.
    need_so_exe = (
        (not args.skip_super_outline)
        or (not args.skip_headless)
        or (args.focus in ("all", "startup") and not args.skip_wiki and (args.no_hyperfine or not shutil.which("hyperfine")))
    )
    so_exe: Path | None = None
    if need_so_exe:
        so_exe = (
            args.super_outline_bin.resolve()
            if args.super_outline_bin
            else cargo_build_executable(["--no-default-features", "-p", "flowie-app", "--bench", "super_outline"], "super_outline")
        )

    if not args.skip_super_outline:
        assert so_exe is not None
        so_out_dir = raw_dir / "super_outline"
        so_out_dir.mkdir(parents=True, exist_ok=True)
        so_env = {**os.environ, "FLOWIE_BENCH_ARTICLES": str(args.articles)}
        for idx in range(args.warmup + args.runs):
            phase = f"warmup {idx + 1}/{args.warmup}" if idx < args.warmup else f"run {idx - args.warmup + 1}/{args.runs}"
            print(f"[bench-baseline] super_outline ({phase}, articles={args.articles})", flush=True)
            proc = subprocess.run([str(so_exe)], cwd=ROOT, env=so_env, text=True, stdout=subprocess.PIPE, check=True)
            if idx >= args.warmup:
                run_no = idx - args.warmup + 1
                (so_out_dir / f"run-{run_no:02d}.md").write_text(proc.stdout, encoding="utf-8")

    # 2. Cold-process startup via scripts/bench/wikipedia.py (or direct fallback)
    if args.focus in ("all", "startup") and not args.skip_wiki:
        zh_md = args.zh.resolve() if args.zh else Path(manifest["corpora"]["zh"]["path"])  # type: ignore[index]
        en_md = args.en.resolve() if args.en else Path(manifest["corpora"]["en"]["path"])  # type: ignore[index]
        wiki_out = raw_dir / "wikipedia"
        wiki_out.mkdir(parents=True, exist_ok=True)
        if not args.no_hyperfine and shutil.which("hyperfine"):
            cmd = [
                sys.executable,
                str(BENCH_DIR / "wikipedia.py"),
                str(zh_md),
                str(en_md),
                "--runs",
                str(args.wiki_runs),
                "--warmup",
                str(args.wiki_warmup),
                "--out",
                str(wiki_out),
            ]
            print(f"[bench-baseline] $ {' '.join(cmd)}", flush=True)
            subprocess.run(cmd, cwd=ROOT, check=True)
        else:
            assert so_exe is not None
            print("[bench-baseline] running direct super_outline wikipedia fallback (no hyperfine)", flush=True)
            run_fallback_wikipedia_direct(so_exe, zh_md, en_md, args.wiki_runs, args.wiki_warmup, wiki_out)

    # 3. flowie-debug headless UI & IPC sampling
    if not args.skip_headless:
        fd_exe = (
            args.flowie_debug_bin.resolve()
            if args.flowie_debug_bin
            else cargo_build_executable(["-p", "flowie-debug"], "flowie-debug")
        )
        if args.focus in ("all", "startup", "scroll"):
            bui_dir = raw_dir / "bench_ui"
            bui_dir.mkdir(parents=True, exist_ok=True)
            for run_no in range(1, args.headless_runs + 1):
                out_file = bui_dir / f"run-{run_no:02d}.json"
                cmd = [
                    str(fd_exe),
                    "bench-ui",
                    "--nodes",
                    str(args.headless_nodes),
                    "--frames",
                    str(args.frames),
                    "--out",
                    str(out_file),
                ]
                print(f"[bench-baseline] $ {' '.join(cmd)}", flush=True)
                subprocess.run(cmd, cwd=ROOT, stdout=subprocess.DEVNULL, check=True)

        assert so_exe is not None
        probe_md = Path(manifest["corpora"]["probe"]["path"])  # type: ignore[index]
        print(f"[bench-baseline] flowie-debug --headless IPC sampling (focus={args.focus})", flush=True)
        ipc_events = run_headless_process_sampling(
            fd_exe,
            so_exe,
            probe_md,
            focus=args.focus,
            perf_frames=args.frames,
            scroll_sweeps=args.scroll_sweeps,
            typing_chars=args.typing_chars,
        )
        ipc_dir = raw_dir / "headless_ipc"
        ipc_dir.mkdir(parents=True, exist_ok=True)
        (ipc_dir / "session.jsonl").write_text(
            "".join(json.dumps(ev, ensure_ascii=False) + "\n" for ev in ipc_events),
            encoding="utf-8",
        )

    # Update `latest` symlink for ergonomic follow-up commands.
    latest_link = args.out.resolve() / "latest"
    if latest_link.is_symlink() or latest_link.exists():
        if latest_link.is_symlink() or latest_link.is_file():
            latest_link.unlink()
    try:
        latest_link.symlink_to(report_dir.name)
    except OSError:
        pass

    agg_ns = argparse.Namespace(dir=report_dir, out_json=None, out_md=None, print_md=True)
    return cmd_aggregate(agg_ns)


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="subcommand", required=True)

    p_corpus = sub.add_parser("corpus", help="Generate isolated deterministic synthetic zh/en/probe Markdown outlines")
    p_corpus.add_argument(
        "--out",
        type=Path,
        default=ROOT / "target/bench-data/baseline-corpora",
        help="isolated output folder (default: target/bench-data/baseline-corpora)",
    )
    p_corpus.add_argument("--wiki-articles", type=int, default=4000, help="articles per zh/en wiki file (1 + 13*N nodes; default: 4000 = 52,001 nodes)")
    p_corpus.add_argument("--probe-articles", type=int, default=3800, help="articles in mixed probe file (3 + 13*N nodes; default: 3800 = 49,403 nodes)")
    p_corpus.add_argument("--seed", type=lambda s: int(s, 0), default=DEFAULT_SEED, help="deterministic 64-bit RNG seed")

    p_sample = sub.add_parser("sample", help="Run reproducible baseline sampling and aggregate results")
    p_sample.add_argument("--focus", choices=("all", "startup", "scroll", "input"), default="all", help="restrict sampling to one baseline domain")
    p_sample.add_argument("--out", type=Path, default=ROOT / "target/bench-data/baselines", help="base directory for baseline reports")
    p_sample.add_argument("--tag", help="report subdirectory name (default: YYYYMMDD-HHMMSS)")
    p_sample.add_argument("--corpora-dir", type=Path, help="directory for generated synthetic Markdown corpora")
    p_sample.add_argument("--articles", type=int, default=19000, help="FLOWIE_BENCH_ARTICLES for super_outline (default: 19000 = 247,001 nodes)")
    p_sample.add_argument("--runs", type=int, default=5, help="measured super_outline runs (default: 5)")
    p_sample.add_argument("--warmup", type=int, default=1, help="warmup super_outline runs (default: 1)")
    p_sample.add_argument("--skip-super-outline", action="store_true", help="skip super_outline 247k table runs")
    p_sample.add_argument("--wiki-articles", type=int, default=4000, help="synthetic articles per zh/en corpus when --zh/--en omitted")
    p_sample.add_argument("--wiki-runs", type=int, default=10, help="measured cold-process wikipedia.py runs (default: 10)")
    p_sample.add_argument("--wiki-warmup", type=int, default=2, help="warmup cold-process wikipedia.py runs (default: 2)")
    p_sample.add_argument("--zh", type=Path, help="optional existing Chinese Markdown corpus for wikipedia.py")
    p_sample.add_argument("--en", type=Path, help="optional existing English Markdown corpus for wikipedia.py")
    p_sample.add_argument("--skip-wiki", action="store_true", help="skip wikipedia.py cold-process startup runs")
    p_sample.add_argument("--no-hyperfine", action="store_true", help="use direct super_outline wikipedia runner instead of hyperfine")
    p_sample.add_argument("--skip-headless", action="store_true", help="skip flowie-debug bench-ui and --headless IPC sampling")
    p_sample.add_argument("--headless-nodes", type=int, default=50000, help="node count for flowie-debug bench-ui (default: 50000)")
    p_sample.add_argument("--headless-runs", type=int, default=3, help="measured flowie-debug bench-ui runs (default: 3)")
    p_sample.add_argument("--probe-articles", type=int, default=3800, help="articles for flowie-debug --headless isolated SQLite probe (~49.4k nodes)")
    p_sample.add_argument("--frames", type=int, default=30, help="frame count per shot.perf / bench-ui scene (default: 30)")
    p_sample.add_argument("--scroll-sweeps", type=int, default=2, help="full 0..0.98 ratio scroll sweeps in headless IPC (default: 2)")
    p_sample.add_argument("--typing-chars", type=int, default=24, help="characters typed per script (ASCII & CJK) at top and deep rows (default: 24)")
    p_sample.add_argument("--super-outline-bin", type=Path, help="use prebuilt super_outline binary without invoking cargo build")
    p_sample.add_argument("--flowie-debug-bin", type=Path, help="use prebuilt flowie-debug binary without invoking cargo build")
    p_sample.add_argument("--dry-run", action="store_true", help="print planned commands without building or running any binaries")

    p_agg = sub.add_parser("aggregate", help="Aggregate an existing raw baseline directory into summary.json and summary.md")
    p_agg.add_argument("dir", type=Path, help="report or raw directory containing super_outline/, wikipedia/, bench_ui/, or headless_ipc/")
    p_agg.add_argument("--out-json", type=Path, help="override output path for summary.json")
    p_agg.add_argument("--out-md", type=Path, help="override output path for summary.md")
    p_agg.add_argument("--print-md", action="store_true", help="print rendered Markdown summary to stdout")

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)
    if args.subcommand == "corpus":
        return cmd_corpus(args)
    if args.subcommand == "sample":
        return cmd_sample(args)
    if args.subcommand == "aggregate":
        return cmd_aggregate(args)
    parser.error(f"unknown subcommand: {args.subcommand}")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
