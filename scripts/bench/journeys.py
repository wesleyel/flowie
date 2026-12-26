#!/usr/bin/env python3
"""Measure editing, page find and Markdown transfers without changing release snapshots."""
import argparse
import datetime as dt
import json
from pathlib import Path
import platform
import re
import subprocess
import tempfile

if __package__:
    from .bench_support import ROOT, build_bench, describe, percentiles, run
else:
    from bench_support import ROOT, build_bench, describe, percentiles, run

GROUPS = {
    "edit": ("编辑 / Edit", ("type", "fold", "unfold")),
    "query": ("页内查找 / Page find", ("find", "narrow")),
    "io": ("Markdown 文件 / Markdown files", ("import", "export")),
}
ACTIONS = {
    "type": ("输入一个汉字 / Type one CJK character", ("apply", "draw")),
    "fold": ("全部收起 / Fold all", ("apply", "draw")),
    "unfold": ("全部展开 / Unfold all", ("apply", "draw")),
    "find": ("新查 / Find · journey", ("dispatch", "settle", "draw")),
    "narrow": ("收窄 / Refine · journeyn", ("dispatch", "settle", "draw")),
    "import": ("导入 / Import", ("read", "parse", "map_apply", "open_db", "commit", "open_view", "draw")),
    "export": ("导出 / Export", ("snapshot", "serialize", "create", "write", "flush")),
}
PHASES = {
    "apply": "更新大纲", "draw": "首帧构建", "dispatch": "提交查询", "settle": "扫描至结果应用",
    "read": "读取", "parse": "解析", "map_apply": "映射并建树", "open_db": "打开新库",
    "commit": "批量提交", "open_view": "打开视图", "snapshot": "取快照", "serialize": "序列化",
    "create": "新建文件", "write": "写入", "flush": "刷新缓冲", "total": "全程",
}


def stats(values, warmup):
    """First observation stands alone. Following warm-ups are never counted."""
    samples = values[1 + warmup:]
    p50, p95 = percentiles(samples)
    return {"first_ms": values[0] / 1e6, "p50_ms": p50 / 1e6, "p95_ms": p95 / 1e6, "n": len(samples)}


def _unique_fields(pairs):
    # json.loads normally drops earlier occurrences before phase/total validation.
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("duplicate JSON field in benchmark trace")
    return fields


def read_trace(path, focus, articles, warmup, runs):
    header, *rounds = [json.loads(line, object_pairs_hook=_unique_fields) for line in path.read_text().splitlines()]
    if (not isinstance(header, dict) or header.get("focus") != focus or type(header.get("debug_assertions")) is not bool
            or len(rounds) != runs + warmup + 1):
        raise ValueError(f"invalid {focus} header or sample count")
    f = header.get("fixture")
    counts = ("articles", "nodes", "depth", "codepoints", "utf8_bytes")
    if (not isinstance(f, dict) or any(type(f.get(key)) is not int for key in counts)
            or f["articles"] != articles or f["nodes"] != 13 * articles + 1 or f["depth"] != 4
            or not 0 < f["codepoints"] <= f["utf8_bytes"] <= 4 * f["codepoints"]
            or not isinstance(f.get("sha256"), str) or not re.fullmatch("[0-9a-f]{64}", f["sha256"])):
        raise ValueError(f"invalid {focus} fixture")
    actions = GROUPS[focus][1]
    for i, batch in enumerate(rounds):
        if (not isinstance(batch, list) or not all(isinstance(r, dict) for r in batch)
                or [sample.get("action") for sample in batch] != list(actions)):
            raise ValueError(f"{focus} round {i}: unexpected action sequence")
        for sample in batch:
            phases, total = sample.get("phases_ns"), sample.get("total_ns")
            if (not isinstance(phases, dict) or set(phases) != set(ACTIONS[sample["action"]][1])
                    or type(total) is not int or total <= 0
                    or not all(type(t) is int and t >= 0 for t in phases.values()) or sum(phases.values()) != total):
                raise ValueError(f"{focus} round {i}: invalid timing for {sample['action']}")
    summary = {}
    for index, name in enumerate(actions):
        observations = [batch[index] for batch in rounds]
        summary[name] = {"total": stats([r["total_ns"] for r in observations], warmup)}
        for phase in ACTIONS[name][1]:
            summary[name][phase] = stats([r["phases_ns"][phase] for r in observations], warmup)
    return f, header["debug_assertions"], summary


def render(report):
    f, machine = report["fixture"], report["machine"]
    lines = [
        "# Flowie · 大文件实测 / Large-outline measurements", "",
        f"{f['nodes']:,} 节点 / nodes · {f['depth']} 层 / levels · "
        f"{f['codepoints']:,} Markdown 码点 / code points · {f['utf8_bytes']:,} UTF-8 bytes",
        "", f"{machine['cpu']} · {machine['os']} · {machine['arch']} · {report['build']} · "
        f"`{report['revision'][:12]}`{' (dirty)' if report['dirty'] else ''} · GPUI 1280 × 800",
        "", f"首次单列 / first shown separately · 预热 / discarded: {report['warmup']} · "
        f"统计 / measured: {report['runs']} per action · ms",
        "", "首次是各操作在本进程中的第一次，不是冷盘启动。分阶段 P95 不相加。",
        "First use per action, not cold disk. Totals are measured per sample, not sums of percentiles.",
    ]
    if report["build"] == "debug" or report["runs"] < 20:
        lines += ["", "**仅作流程验证，勿用于对外性能结论。 / Smoke only, not a performance claim.**"]
    for focus, group in report["groups"].items():
        lines += ["", f"## {GROUPS[focus][0]}", ""]
        if focus == "query":
            lines += [f"命中 / hits: {2*f['articles']:,} → {f['articles']:,}. "
                      "一次发布全部结果。 / Results publish as one batch.", ""]
        if focus == "io":
            lines += [
                "导入的 `commit` 包含复制待保存节点、同步写入新 SQLite 库和释放临时批次，不是纯 SQL 耗时，也不走桌面后台写入队列。",
                "Import `commit` includes cloning pending nodes, writing them synchronously to a fresh SQLite database "
                "and dropping the temporary batch. It measures more than SQL and bypasses the desktop background writer.",
                "导出计至缓冲刷新，不含 fsync。 / Export ends at flush, not fsync.", "",
            ]
        lines += ["| 操作 / Action | 阶段 / Stage | 首次 / First | P50 | P95 |",
                  "|:--|:--|--:|--:|--:|"]
        for name, timings in group.items():
            for phase, t in timings.items():
                title = f"**{ACTIONS[name][0]}**" if phase == "total" else ""
                lines.append(f"| {title} | {PHASES[phase]} / {phase.replace('_', ' ')} | "
                             f"{t['first_ms']:.4f} | {t['p50_ms']:.4f} | {t['p95_ms']:.4f} |")
    lines += ["", "首帧计到无头 GPUI 画完，不含物理按键、输入法和屏幕呈现。",
              "Headless GPUI draw, not key-to-screen latency. No keyboard, IME or display presentation.",
              "", "方法 / Method: `docs/dev/performance.md` · 数据 / Data: `summary.json`, `*.jsonl`."]
    return "\n".join(lines) + "\n"


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog='Method: docs/dev/performance.md')
    parser.add_argument("--focus", choices=("all", *GROUPS), default="all",
                        help="edit: type/fold/unfold; query: find/narrow; io: import/export")
    parser.add_argument("--articles", type=int, default=19000)
    parser.add_argument("--runs", type=int, default=20, help="measured rounds after first use and warm-up")
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--debug", action="store_true", help="fast validation, not for publication")
    parser.add_argument("--out", type=Path, default=ROOT / "target/bench-data/results")
    args = parser.parse_args()
    if args.runs < 1 or args.warmup < 0 or not 315 <= args.articles <= 100000:
        parser.error("use --runs >= 1, --warmup >= 0 and --articles between 315 and 100000")
    exe = build_bench(release=not args.debug)
    args.out.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="journeys-", dir=args.out)).resolve()
    print(f"Report: {out}", flush=True)
    cpu = command("sysctl", "-n", "machdep.cpu.brand_string") if platform.system() == "Darwin" else platform.processor()
    report = {
        "schema": "flowie.journeys.v1", "started_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "machine": {"cpu": cpu or "unknown", "os": platform.platform(), "arch": platform.machine()},
        "revision": command("git", "rev-parse", "HEAD"), "dirty": bool(command("git", "status", "--porcelain")),
        "build": "debug" if args.debug else "release", "rustc": command("rustc", "-V"),
        "binary_sha256": describe(exe)["sha256"], "viewport": [1280, 800],
        "warmup": args.warmup, "runs": args.runs, "groups": {},
    }
    for focus in GROUPS if args.focus == "all" else [args.focus]:
        trace = out / f"{focus}.jsonl"
        with trace.open("x") as stream:
            run(exe, "journeys", focus, str(args.articles), str(1 + args.warmup + args.runs),
                cwd=ROOT, stdout=stream)
        fixture, debug, group = read_trace(trace, focus, args.articles, args.warmup, args.runs)
        if fixture != report.setdefault("fixture", fixture) or debug != args.debug:
            raise ValueError(f"{focus}: different fixture or debug profile")
        report["groups"][focus] = group
    markdown = render(report)
    (out / "summary.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (out / "summary.md").write_text(markdown, encoding="utf-8")
    print(markdown)


if __name__ == "__main__":
    main()
