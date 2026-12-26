#!/usr/bin/env python3
"""Lightweight fixture verification for scripts/bench/baseline.py.

Runs entirely in isolated temporary directories without invoking cargo, Flowie binaries, or browsers:
  python3 -m unittest scripts/bench/test_baseline.py -v
"""

from __future__ import annotations

import io
import json
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading
import unittest
from contextlib import redirect_stdout


BENCH_DIR = Path(__file__).resolve().parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import baseline  # noqa: E402
import record as bench_record  # noqa: E402


def make_super_outline_fixture(scale: float = 1.0) -> str:
    """Build a lightweight Markdown step table matching every label emitted by `super_outline.rs`."""

    def t(base_ms: float) -> str:
        return f"{round(base_ms * scale, 1):.1f} ms"

    rows: list[tuple[str, str, str]] = [
        ("articles / expected nodes", "", "500 / 6501"),
        ("generate corpus items", t(12.0), "18.4 MB"),
        ("insert items into Tree", t(8.5), "34.2 MB"),
        ("save 250k tree to SQLite", t(95.0), "34.2 MB"),
        ("SQLite file size", "", "12.5 MB"),
        ("Workspace::open (load from SQLite)", t(170.0), "142.0 MB"),
        ("loaded node count", "", "6501"),
        ("NodePage::new (flatten + list reset)", t(75.0), "168.0 MB"),
        ("startup first render (sync_heights + HeightMap + List)", t(3.0), f"{round(175.0 * scale, 1):.1f} MB"),
        ("warm render (no dirty heights)", t(5.0), "175.0 MB"),
        ("zoom_in to Wikipedia: open_zoom only", t(28.0), "176.0 MB"),
        ("zoom_in to Wikipedia: render (sync_heights + List)", t(2.5), "176.0 MB"),
        ("zoom_out back to Home: open_zoom only", t(27.0), "176.0 MB"),
        ("zoom_out back to Home: render (sync_heights + List)", t(2.6), "176.0 MB"),
        ("zoom_in to 1 article (13 rows) + render", t(8.0), "176.0 MB"),
        ("zoom_out back to Wikipedia: open_zoom only", t(26.0), "176.0 MB"),
        ("zoom_out back to Wikipedia: render (sync_heights + List)", t(2.4), "176.0 MB"),
        ("collapse mid_article: set_fold", t(1.2), "176.0 MB"),
        ("collapse mid_article: render (sync_heights + List)", t(1.0), "176.0 MB"),
        ("expand mid_article: set_fold", t(1.3), "176.0 MB"),
        ("expand mid_article: render (sync_heights + List)", t(1.1), "176.0 MB"),
        ("collapse Wikipedia (247k -> 1 row): set_fold", t(1.6), "150.0 MB"),
        ("collapse Wikipedia: render (sync_heights + List)", t(0.1), "150.0 MB"),
        ("expand Wikipedia (1 -> 247k rows): set_fold", t(25.0), "176.0 MB"),
        ("expand Wikipedia: render (sync_heights + List)", t(1.4), "176.0 MB"),
        ("collapse all: show_levels + render", t(11.0), "150.0 MB"),
        ("  collapse all: through first draw", "", t(10.6)),
        ("expand all: show_levels + render", t(36.0), "176.0 MB"),
        ("  expand all: through first draw", "", t(34.8)),
        ('Ctrl+F set_query("l") only', t(14.0), "180.0 MB"),
        ('Ctrl+F set_query("l") render', t(62.0), "180.0 MB"),
        ('Ctrl+F set_query("li") only', t(6.0), "178.0 MB"),
        ('Ctrl+F set_query("li") render', t(54.0), "178.0 MB"),
        ('Ctrl+F set_query("另外") only', t(2.4), "178.0 MB"),
        ('Ctrl+F set_query("另外") render', t(52.6), "178.0 MB"),
        ('Ctrl+F set_query("w") only', t(16.0), "181.0 MB"),
        ('Ctrl+F set_query("w") render', t(64.0), "181.0 MB"),
        ('Ctrl+F set_query("wh") only', t(7.0), "179.0 MB"),
        ('Ctrl+F set_query("wh") render', t(55.0), "179.0 MB"),
        ('Ctrl+F set_query("whale") only', t(3.0), "179.0 MB"),
        ('Ctrl+F set_query("whale") render', t(51.0), "179.0 MB"),
        ('  Ctrl+F hits for "whale"', "", "1240"),
        ('Ctrl+P quick_find("另", limit=40)', t(1.8), "179.0 MB"),
        ('Ctrl+P input("另")', t(0.2), "179.0 MB"),
        ('Ctrl+P results("另")', t(2.0), "179.0 MB"),
        ('Ctrl+P quick_find("另外", limit=40)', t(1.5), "179.0 MB"),
        ('Ctrl+P input("另外")', t(0.2), "179.0 MB"),
        ('Ctrl+P results("另外")', t(1.8), "179.0 MB"),
        ('Ctrl+P quick_find("wh", limit=40)', t(1.7), "179.0 MB"),
        ('Ctrl+P input("wh")', t(0.2), "179.0 MB"),
        ('Ctrl+P results("wh")', t(1.9), "179.0 MB"),
        ('Ctrl+P quick_find("whale", limit=40)', t(1.4), "179.0 MB"),
        ('Ctrl+P input("whale")', t(0.2), "179.0 MB"),
        ('Ctrl+P results("whale")', t(1.6), "179.0 MB"),
        ("edit typing inside search results + render", t(4.2), "179.0 MB"),
        ("structural edit (create_after) inside search results + render", t(5.6), "179.0 MB"),
        ("clear search -> 247k rows + render", t(29.0), "176.0 MB"),
        ("create node: commit_structure", t(1.5), "176.0 MB"),
        ("create node: render (sync_heights + List)", t(2.1), "176.0 MB"),
        ("move_down node: move + commit_structure", t(1.4), "176.0 MB"),
        ("move_down node: render (sync_heights + List)", t(2.0), "176.0 MB"),
        ("delete node: delete + commit_structure", t(1.3), "176.0 MB"),
        ("delete node: render (sync_heights + List)", t(1.9), "176.0 MB"),
        ("5 consecutive deletes + renders", t(16.0), "176.0 MB"),
        ("outside edit of 1 row while searching + render", t(3.1), "179.0 MB"),
        ("outside edit of 200 rows while searching + render", t(9.4), "179.0 MB"),
        ("  Wikipedia's children", "", "500"),
        ("create among Wikipedia's children + render", t(4.8), "176.0 MB"),
        ("move_down among Wikipedia's children + render", t(4.5), "176.0 MB"),
        ("delete among Wikipedia's children + render", t(4.4), "176.0 MB"),
        ("mirror one bullet into 50 places + render", t(6.8), "177.0 MB"),
        ("typing in a bullet with 50 mirrors + render", t(5.2), "177.0 MB"),
        ("Cmd+Z content undo (fast-path) + render", t(2.8), "176.0 MB"),
        ("Cmd+Shift+Z content redo + render", t(2.9), "176.0 MB"),
        ("Cmd+Z structural undo (incremental revert) + render", t(3.7), "176.0 MB"),
        ("Cmd+A full 247k block select + render (no ListState re-entrancy)", t(6.1), "178.0 MB"),
        ('[[ link input("[[") + immediate first draw', t(3.4), "178.0 MB"),
        ('[[ link input("w") + immediate first draw', t(3.2), "178.0 MB"),
        ('[[ link input("wh") + immediate first draw', t(3.1), "178.0 MB"),
        ('[[ link input("whale") + immediate first draw', t(3.0), "178.0 MB"),
        ('[[ link async QuickFind settle ("whale") + render', t(4.6), "178.0 MB"),
        ("inline query {{query whale}}: create + initial eval + render", t(18.0), "180.0 MB"),
        ("inline query {{query whale}}: warm render", t(3.5), "180.0 MB"),
        ("typing on neighbor while {{query whale}} visible + render", t(4.0), "180.0 MB"),
        ("create_after while {{query whale}} visible + render", t(5.1), "180.0 MB"),
        ("open_and_locate deep article near row ~246k + render", t(9.2), "180.0 MB"),
        ("smooth WheelScroll (+180 px down & -180 px up) near row ~246k + renders", t(42.0), "180.0 MB"),
        ("zoom_in from Home deep scroll position directly to article + render", t(6.0), "180.0 MB"),
        ("zoom_out 1 level (article -> Wikipedia intermediate ancestor) + render", t(24.0), "180.0 MB"),
        ("zoom_out 2nd level (Wikipedia -> Home preserving outer ZoomOrigin) + render", t(26.5), "180.0 MB"),
        ("7-line aligned LaTeX formula: display layout + render", t(8.4), "182.0 MB"),
        ("7-line aligned LaTeX formula: active edit + live preview render", t(6.2), "182.0 MB"),
        ("7-line aligned LaTeX formula: tolerant malformed edit + preview render", t(6.5), "182.0 MB"),
        ("drag-move 20 pointer events after bulk expand near row ~247k (hit-test)", t(1.8), "182.0 MB"),
        ("drag-move drop indicator frame render near row ~247k (mid-refinement)", t(3.6), "182.0 MB"),
        ("drag perform_drop reorder near row ~247k + render", t(4.9), "182.0 MB"),
        ("qualifying sidebar rows (Wikipedia expanded)", "", "501"),
        ("PageHost::new + open ~19k-item virtualized sidebar + render", t(19.5), "186.0 MB"),
        ("warm render with ~19k-item virtualized sidebar open", t(4.4), "186.0 MB"),
        ("typing edit while ~19k-item virtualized sidebar open + render", t(4.8), "186.0 MB"),
    ]
    lines = ["| step | time | live heap / value |", "|---|---:|---:|"]
    for name, time_s, val_s in rows:
        lines.append(f"| {name} | {time_s} | {val_s} |")
    return "\n".join(lines) + "\n"


def write_wikipedia_fixture(wiki_dir: Path, *, hyperfine_v2: bool = True) -> None:
    wiki_dir.mkdir(parents=True, exist_ok=True)
    inputs = {
        "git": "deadbeef",
        "runs": 4,
        "warmup": 1,
        "inputs": {
            "zh": {"path": "/tmp/wiki-zh.md", "bytes": 10 * 1024 * 1024, "sha256": "aa", "nodes": 52001, "root_rows": 1},
            "en": {"path": "/tmp/wiki-en.md", "bytes": 12 * 1024 * 1024, "sha256": "bb", "nodes": 52001, "root_rows": 1},
        },
    }
    (wiki_dir / "inputs.json").write_text(json.dumps(inputs, indent=2), encoding="utf-8")

    zh_phases = [
        {"open_ms": 120.0, "collapse_ms": 4.0, "expand_ms": 18.0},
        {"open_ms": 130.0, "collapse_ms": 4.2, "expand_ms": 19.0},
        {"open_ms": 125.0, "collapse_ms": 4.1, "expand_ms": 18.5},
        {"open_ms": 160.0, "collapse_ms": 5.0, "expand_ms": 22.0},
    ]
    en_phases = [
        {"open_ms": 110.0, "collapse_ms": 3.8, "expand_ms": 16.0},
        {"open_ms": 115.0, "collapse_ms": 3.9, "expand_ms": 17.0},
        {"open_ms": 112.0, "collapse_ms": 4.0, "expand_ms": 16.5},
        {"open_ms": 140.0, "collapse_ms": 4.6, "expand_ms": 20.0},
    ]
    (wiki_dir / "zh-phases.json").write_text(json.dumps(zh_phases, indent=2), encoding="utf-8")
    (wiki_dir / "en-phases.json").write_text(json.dumps(en_phases, indent=2), encoding="utf-8")

    if hyperfine_v2:
        mib = 1024 * 1024
        wall = {
            "results": [
                {
                    "name": "zh",
                    "measurements": [
                        {"time_wall_clock": {"value": 0.21}, "memory_peak_resident": {"value": 180 * mib}},
                        {"time_wall_clock": {"value": 0.23}, "memory_peak_resident": {"value": 184 * mib}},
                        {"time_wall_clock": {"value": 0.22}, "memory_peak_resident": {"value": 182 * mib}},
                        {"time_wall_clock": {"value": 0.28}, "memory_peak_resident": {"value": 190 * mib}},
                    ],
                },
                {
                    "name": "en",
                    "measurements": [
                        {"time_wall_clock": {"value": 0.19}, "memory_peak_resident": {"value": 170 * mib}},
                        {"time_wall_clock": {"value": 0.20}, "memory_peak_resident": {"value": 172 * mib}},
                        {"time_wall_clock": {"value": 0.20}, "memory_peak_resident": {"value": 171 * mib}},
                        {"time_wall_clock": {"value": 0.25}, "memory_peak_resident": {"value": 176 * mib}},
                    ],
                },
            ]
        }
    else:
        wall = {
            "results": [
                {"name": "zh", "times": [0.21, 0.23, 0.22, 0.28]},
                {"name": "en", "times": [0.19, 0.20, 0.20, 0.25]},
            ]
        }
    (wiki_dir / "wall-clock.json").write_text(json.dumps(wall, indent=2), encoding="utf-8")


def make_bench_ui_fixture(scale: float = 1.0) -> dict:
    return {
        "node_count": 5000,
        "root_count": 250,
        "seed_ms": round(14.0 * scale, 2),
        "scenes": [
            {
                "scene": "outline_sidebar_closed",
                "frames": 20,
                "initial_draw_ms": round(6.0 * scale, 2),
                "p50_ms": round(2.2 * scale, 2),
                "p95_ms": round(2.8 * scale, 2),
                "max_ms": round(3.4 * scale, 2),
                "avg_ms": round(2.3 * scale, 2),
                "quad_count": 310,
            },
            {
                "scene": "outline_sidebar_open",
                "frames": 20,
                "initial_draw_ms": round(8.5 * scale, 2),
                "p50_ms": round(3.1 * scale, 2),
                "p95_ms": round(3.9 * scale, 2),
                "max_ms": round(4.5 * scale, 2),
                "avg_ms": round(3.2 * scale, 2),
                "quad_count": 520,
            },
            {
                "scene": "search_filtered",
                "frames": 20,
                "initial_draw_ms": round(11.0 * scale, 2),
                "p50_ms": round(1.9 * scale, 2),
                "p95_ms": round(2.4 * scale, 2),
                "max_ms": round(2.9 * scale, 2),
                "avg_ms": round(2.0 * scale, 2),
                "quad_count": 240,
            },
        ],
    }


class BaselineHarnessTests(unittest.TestCase):
    def test_summarize_samples_quantiles_match_record_py_convention(self) -> None:
        # 20 samples 1..20 -> median = 10.5, nearest-rank p95 = ceil(0.95 * 20) - 1 = index 18 -> 19.0
        stats = baseline.summarize_samples([float(i) for i in range(20, 0, -1)])
        self.assertEqual(stats["n"], 20)
        self.assertEqual(stats["median"], 10.5)
        self.assertEqual(stats["p95"], 19.0)
        self.assertEqual(stats["mean"], 10.5)
        self.assertEqual(stats["min"], 1.0)
        self.assertEqual(stats["max"], 20.0)
        self.assertGreater(stats["stdev"], 5.9)

        single = baseline.summarize_samples([7.25])
        self.assertEqual(single["n"], 1)
        self.assertEqual(single["median"], 7.25)
        self.assertEqual(single["p95"], 7.25)
        self.assertEqual(single["stdev"], 0.0)

    def test_synthetic_corpora_are_deterministic_and_isolated(self) -> None:
        with tempfile.TemporaryDirectory() as d1, tempfile.TemporaryDirectory() as d2:
            m1 = baseline.generate_corpora(Path(d1), wiki_articles=6, probe_articles=5)
            m2 = baseline.generate_corpora(Path(d2), wiki_articles=6, probe_articles=5)

            for kind, expected_nodes in (("zh", 1 + 6 * 13), ("en", 1 + 6 * 13), ("probe", 3 + 5 * 13)):
                c1 = m1["corpora"][kind]
                c2 = m2["corpora"][kind]
                self.assertEqual(c1["expected_nodes"], expected_nodes)
                self.assertEqual(c1["sha256"], c2["sha256"])
                text = Path(c1["path"]).read_text(encoding="utf-8")
                bullet_lines = [ln for ln in text.splitlines() if ln.lstrip().startswith("- ")]
                self.assertEqual(len(bullet_lines), expected_nodes)

            probe_text = Path(m1["corpora"]["probe"]["path"]).read_text(encoding="utf-8")
            self.assertIn(baseline.PROBE_TOP_TAG, probe_text)
            self.assertIn(baseline.PROBE_DEEP_TAG, probe_text)

    def test_super_outline_multi_run_aggregation_and_record_py_agreement(self) -> None:
        out_1 = make_super_outline_fixture(1.0)
        out_2 = make_super_outline_fixture(1.2)
        out_3 = make_super_outline_fixture(1.1)

        # Single-run values must match record.py's parse_app_run where metrics overlap.
        rec_app, rec_ext = bench_record.parse_app_run(out_1)
        single = baseline.parse_super_outline_run(out_1)
        self.assertEqual(single["startup"]["cold_open_total_ms"], rec_app["cold_open"]["total"])
        self.assertEqual(single["startup"]["page_host_sidebar_19k_open_ms"], rec_ext["sidebar_19k_open"])
        self.assertEqual(single["scroll"]["deep_locate_246k_ms"], rec_ext["deep_locate_246k"])
        self.assertEqual(single["input_redraw"]["link_key_full_ms"], rec_ext["link_keystroke"])
        self.assertEqual(single["input_redraw"]["sidebar_19k_typing_ms"], rec_ext["sidebar_19k_typing"])

        # Previously-dropped steps are now captured.
        self.assertEqual(single["scroll"]["smooth_wheel_roundtrip_246k_ms"], 42.0)
        self.assertEqual(single["scroll"]["post_expand_drag_hittest_20_events_ms"], 1.8)
        self.assertEqual(single["input_redraw"]["link_open_brackets_ms"], 3.4)
        self.assertEqual(single["input_redraw"]["ctrl_f_zh_1char_total_ms"], 76.0)
        self.assertEqual(single["input_redraw"]["ctrl_f_en_1char_total_ms"], 80.0)

        agg = baseline.aggregate_super_outline_runs([out_1, out_2, out_3])
        # scales [1.0, 1.2, 1.1] on 42.0 -> [42.0, 50.4, 46.2], median = 46.2, p95 = 50.4
        wheel_stats = agg["scroll"]["smooth_wheel_roundtrip_246k_ms"]
        self.assertEqual(wheel_stats["n"], 3)
        self.assertEqual(wheel_stats["median"], 46.2)
        self.assertEqual(wheel_stats["p95"], 50.4)
        self.assertEqual(wheel_stats["min"], 42.0)
        self.assertEqual(wheel_stats["max"], 50.4)

    def test_wikipedia_aggregation_supports_hyperfine_v2_and_direct_fallback(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            v2_dir = Path(tmp) / "v2"
            write_wikipedia_fixture(v2_dir, hyperfine_v2=True)
            agg_v2 = baseline.aggregate_wikipedia_dir(v2_dir)
            rec_v2 = bench_record.parse_wiki_report(v2_dir)
            self.assertEqual(round(agg_v2["zh"]["open_ms"]["median"], 1), rec_v2["zh"]["openMedian"])
            self.assertEqual(round(agg_v2["zh"]["open_ms"]["p95"], 1), rec_v2["zh"]["openP95"])
            self.assertEqual(round(agg_v2["en"]["peak_rss_mib"]["median"]), rec_v2["en"]["rssMib"])

            v1_dir = Path(tmp) / "v1"
            write_wikipedia_fixture(v1_dir, hyperfine_v2=False)
            agg_v1 = baseline.aggregate_wikipedia_dir(v1_dir)
            self.assertEqual(agg_v1["zh"]["wall_clock_ms"]["median"], 225.0)
            self.assertNotIn("peak_rss_mib", agg_v1["zh"])

    def test_headless_ipc_driver_and_aggregator_over_mock_unix_socket(self) -> None:
        if not hasattr(socket, "AF_UNIX"):
            self.skipTest("AF_UNIX unavailable on this platform")

        sock_path = Path("/tmp") / f"flw-test-{secrets.token_hex(4)}.sock"
        bullets = {
            "10a001": f"Probe top typing anchor {baseline.PROBE_TOP_TAG}",
            "99f999": f"Probe deep typing anchor {baseline.PROBE_DEEP_TAG}",
        }
        active_id = {"current": "10a001"}
        sidebar_state = {"open": False}

        def serve_mock() -> None:
            srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            srv.bind(str(sock_path))
            srv.listen(1)
            try:
                conn, _ = srv.accept()
                with conn, conn.makefile("r", encoding="utf-8") as reader:
                    for line in reader:
                        if not line.strip():
                            continue
                        req = json.loads(line)
                        req_id = req.get("id")
                        method = req["method"]
                        params = req.get("params") or {}
                        if method == "shot.quit":
                            reply = {"id": req_id, "result": "bye"}
                            conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
                            break
                        if method == "shot.state":
                            res = json.dumps({"nodes": 68, "roots": 1, "display_rows": 68, "route": "node", "zoom": "home"})
                        elif method == "shot.idle":
                            res = "idle"
                        elif method == "shot.sidebar":
                            sidebar_state["open"] = bool(params.get("open", True))
                            res = "sidebar"
                        elif method == "shot.scroll":
                            res = "scrolled"
                        elif method == "shot.wheel":
                            res = "wheeled"
                        elif method == "shot.perf":
                            frames = int(params.get("frames", 10))
                            quads = 540 if sidebar_state["open"] else 320
                            res = json.dumps(
                                {
                                    "mode": "headless",
                                    "stats": {
                                        "scene": "headless_ipc",
                                        "frames": frames,
                                        "initial_draw_ms": 2.4,
                                        "p50_ms": 1.8,
                                        "p95_ms": 2.3,
                                        "max_ms": 2.7,
                                        "avg_ms": 1.9,
                                        "quad_count": quads,
                                    },
                                }
                            )
                        elif method == "search":
                            q = params.get("query", "")
                            hit_id = "10a001" if baseline.PROBE_TOP_TAG in q else "99f999"
                            res = f'1 match for {q!r}\n- {bullets[hit_id]}  [id:{hit_id}]  — in Home\n'
                        elif method == "shot.caret":
                            active_id["current"] = str(params["id"]).removeprefix("id:")
                            res = "caret"
                        elif method == "shot.type":
                            cid = active_id["current"]
                            bullets[cid] = bullets[cid] + str(params["text"])
                            res = "typed"
                        elif method == "read":
                            cid = str(params["id"]).removeprefix("id:")
                            res = f"- {bullets[cid]}  [id:{cid}]\n"
                        else:
                            conn.sendall((json.dumps({"id": req_id, "error": f"unexpected {method}"}) + "\n").encode("utf-8"))
                            continue
                        conn.sendall((json.dumps({"id": req_id, "result": res}, ensure_ascii=False) + "\n").encode("utf-8"))
            finally:
                srv.close()
                sock_path.unlink(missing_ok=True)

        thread = threading.Thread(target=serve_mock, daemon=True)
        thread.start()
        try:
            with baseline.HeadlessIpcClient.connect_with_retry(
                sock_path, wait_timeout_s=5.0, rpc_timeout_s=5.0
            ) as client:
                events = baseline.drive_headless_ipc_session(
                    client,
                    focus="all",
                    startup_ready_ms=48.5,
                    idle_samples=4,
                    scroll_sweeps=2,
                    perf_frames=10,
                    typing_chars=6,
                )
                quit_ans, _ = client.call("shot.quit", {})
                self.assertEqual(quit_ans, "bye")
        finally:
            thread.join(timeout=5.0)
            sock_path.unlink(missing_ok=True)

        agg = baseline.aggregate_headless_ipc_jsonl(events)
        self.assertEqual(agg["startup_ready_ms"]["median"], 48.5)
        self.assertEqual(agg["scroll"]["ratio_jump_rpc_ms"]["n"], 10)  # 5 ratios * 2 sweeps
        self.assertEqual(agg["scroll"]["wheel_burst_rpc_ms"]["n"], 8)  # 4 regions * 2 wheel directions
        self.assertEqual(agg["scroll"]["viewport_perf_by_region"]["deep_sidebar_open"]["quad_count"], 540)
        self.assertEqual(agg["input_redraw"]["per_keystroke"]["top_ascii"]["rpc_ms"]["n"], 6)
        self.assertEqual(agg["input_redraw"]["per_keystroke"]["deep_cjk"]["rpc_ms"]["n"], 6)
        self.assertEqual(agg["input_redraw"]["active_caret_perf"]["deep"]["draw_p95_ms"]["median"], 2.3)

    def test_cli_end_to_end_aggregate_and_dry_run(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            report_dir = Path(tmp) / "run-fixture"
            raw = report_dir / "raw"
            (raw / "super_outline").mkdir(parents=True)
            for idx, scale in enumerate((1.0, 1.1, 0.9), start=1):
                (raw / "super_outline" / f"run-{idx:02d}.md").write_text(
                    make_super_outline_fixture(scale), encoding="utf-8"
                )

            write_wikipedia_fixture(raw / "wikipedia" / "wikipedia-abc", hyperfine_v2=True)

            (raw / "bench_ui").mkdir(parents=True)
            for idx, scale in enumerate((1.0, 1.05), start=1):
                (raw / "bench_ui" / f"run-{idx:02d}.json").write_text(
                    json.dumps(make_bench_ui_fixture(scale)), encoding="utf-8"
                )

            (raw / "headless_ipc").mkdir(parents=True)
            ipc_sample = [
                {"kind": "startup_ready", "ready_ms": 55.2},
                {"kind": "session_meta", "nodes": 68, "roots": 1, "display_rows": 68, "route": "node"},
                {"kind": "idle_settle", "index": 0, "rpc_ms": 1.2},
                {"kind": "idle_settle", "index": 1, "rpc_ms": 1.4},
                {"kind": "scroll_ratio", "sweep": 0, "ratio": 0.5, "rpc_ms": 4.5, "net_ms": 3.2},
                {"kind": "scroll_wheel", "region": "deep", "dy": 640.0, "rpc_ms": 19.0, "net_ms": 17.7},
                {
                    "kind": "scroll_perf",
                    "region": "deep_sidebar_closed",
                    "frames": 15,
                    "initial_draw_ms": 2.5,
                    "p50_ms": 1.9,
                    "p95_ms": 2.4,
                    "max_ms": 2.8,
                    "avg_ms": 2.0,
                    "quad_count": 330,
                },
                {"kind": "input_keystroke", "position": "deep", "script": "cjk", "index": 0, "rpc_ms": 3.8, "net_ms": 2.5},
                {
                    "kind": "input_active_perf",
                    "position": "deep",
                    "frames": 15,
                    "initial_draw_ms": 2.6,
                    "p50_ms": 2.1,
                    "p95_ms": 2.6,
                    "max_ms": 3.0,
                    "avg_ms": 2.2,
                    "quad_count": 345,
                },
            ]
            (raw / "headless_ipc" / "session.jsonl").write_text(
                "".join(json.dumps(e) + "\n" for e in ipc_sample), encoding="utf-8"
            )
            (report_dir / "environment.json").write_text(
                json.dumps({"git": "1234abcd", "platform": "macOS-test", "machine": "arm64"}), encoding="utf-8"
            )

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = baseline.main(["aggregate", str(report_dir), "--print-md"])
            self.assertEqual(rc, 0)

            summary_json = json.loads((report_dir / "summary.json").read_text(encoding="utf-8"))
            summary_md = (report_dir / "summary.md").read_text(encoding="utf-8")
            self.assertEqual(summary_json["schemaVersion"], 1)
            self.assertEqual(len(summary_json["sources"]), 4)
            self.assertIn("super_outline", summary_json["startup"])
            self.assertIn("cold_process_wikipedia", summary_json["startup"])
            self.assertIn("headless_bench_ui", summary_json["startup"])
            self.assertIn("headless_ipc_daemon", summary_json["startup"])
            self.assertIn("headless_ipc", summary_json["scroll"])
            self.assertIn("headless_ipc", summary_json["input_redraw"])
            self.assertIn("## 1. Startup (`启动`)", summary_md)
            self.assertIn("## 2. Large-Outline Scrolling (`长大纲滚动`)", summary_md)
            self.assertIn("## 3. Input Redraw (`输入重绘`)", summary_md)

            # Dry-run must print planned commands without touching disk or invoking cargo.
            dry_buf = io.StringIO()
            with redirect_stdout(dry_buf):
                rc_dry = baseline.main(["sample", "--dry-run", "--out", str(Path(tmp) / "never-created")])
            self.assertEqual(rc_dry, 0)
            self.assertFalse((Path(tmp) / "never-created").exists())
            self.assertIn("FLOWIE_BENCH_ARTICLES=19000", dry_buf.getvalue())

            # Empty directory must raise ValueError cleanly.
            empty_dir = Path(tmp) / "empty"
            empty_dir.mkdir()
            with self.assertRaises(ValueError):
                baseline.aggregate_raw_directory(empty_dir)

            # Partial single-domain directory (only wikipedia startup) renders placeholder notes for other sections.
            partial_dir = Path(tmp) / "partial-startup"
            write_wikipedia_fixture(partial_dir / "raw" / "wikipedia", hyperfine_v2=True)
            partial_summary = baseline.aggregate_raw_directory(partial_dir)
            partial_md = baseline.render_summary_markdown(partial_summary)
            self.assertTrue(partial_summary["startup"])
            self.assertFalse(partial_summary["scroll"])
            self.assertFalse(partial_summary["input_redraw"])
            self.assertIn("_No scroll samples in this directory._", partial_md)
            self.assertIn("_No input-redraw samples in this directory._", partial_md)


if __name__ == "__main__":
    unittest.main()
