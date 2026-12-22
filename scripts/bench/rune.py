#!/usr/bin/env python3
"""Compare the two desktop editors in separate processes using one input and undo state."""
import argparse
import datetime as dt
import json
import math
import os
from pathlib import Path
import platform
import re
import subprocess
import tempfile

if __package__:
    from . import journeys
    from .bench_support import ROOT, build_bench, describe, percentiles, run
else:
    import journeys
    from bench_support import ROOT, build_bench, describe, percentiles, run

STRUCTURAL = {"structure": 4, "article": 2}
PAIRED = (*journeys.GROUPS, *STRUCTURAL)
GROUPS = (*PAIRED, "scroll", "wide")
SOURCES = ("articles", "nodes", "depth", "utf8_bytes", "codepoints", "sha256")


def build_rune():
    result = run("cargo", "test", "--release", "--locked", "-p", "flowie-rune", "--lib", "--no-run",
                 "--message-format=json-render-diagnostics", cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8")
    for line in result.stdout.splitlines():
        job = json.loads(line)
        if (job.get("reason") == "compiler-artifact" and job.get("target", {}).get("name") == "flowie_rune"
                and job.get("profile", {}).get("test") and job.get("executable")):
            return Path(job["executable"])
    raise RuntimeError("Cargo did not return the Rune test executable")


def timings(first, values):
    p50, p95 = percentiles(values)
    n = len(values)
    p99 = sorted(values)[math.ceil(0.99 * n) - 1]
    return {"first_ms": first / 1e6, "p50_ms": p50 / 1e6, "p95_ms": p95 / 1e6, "p99_ms": p99 / 1e6, "n": n}


def check_sample(row, name, phases):
    if not isinstance(row, dict) or row.get("action") != name:
        raise ValueError(f"missing {name} event")
    parts = row.get("phases_ns")
    total = row.get("total_ns")
    if (not isinstance(parts, dict) or set(parts) != set(phases)
            or any(type(v) is not int or v < 0 for v in parts.values())
            or type(total) is not int or total <= 0 or total != sum(parts.values())):
        raise ValueError(f"invalid timing for {name}")


def event_names(group, header):
    if group in STRUCTURAL:
        return ["enter", "undo_enter", "move_down", "undo_move"]
    if group == "scroll":
        return ["scroll"] * header["scroll_steps"] + ["jump"]
    if group == "wide":
        actions = ["wide_type"]
        first = [s["action"] for s in header["rounds"][0]]
        if "wide_expand" in first:
            actions.extend(("wide_expand", "wide_collapse"))
        if "wide_scroll" in first:
            actions.extend(["wide_scroll"] * header["scroll_steps"] + ["wide_jump"])
        return actions
    if group == "edit" and header["fixture"]["depth"] == 1:
        return ["type"]
    return list(journeys.GROUPS[group][1])


def phases_for(host, group, name):
    if host == "gpui":
        if group in STRUCTURAL:
            return ("apply", "draw")
        return journeys.ACTIONS[name][1]
    if group == "io":
        return tuple("frame" if phase == "draw" else phase for phase in journeys.ACTIONS[name][1])
    return ("dispatch", "frame")


def analyze(host, group, doc, runs, warmup, steps, state, articles):
    """Recompute every percentile from checked raw samples. Never add phase percentiles."""
    if not isinstance(doc, dict) or doc.get("debug_assertions") is not False:
        raise ValueError("expected a release trace")
    if host == "rune":
        if (doc.get("schema") != "flowie.rune.journeys.v1" or doc.get("group") != group
                or doc.get("samples") != runs or doc.get("warmup") != warmup
                or doc.get("scroll_steps") != steps or doc.get("window") != [1280, 800]):
            raise ValueError("unexpected Rune trace configuration")
    elif doc.get("focus") != group:
        raise ValueError("unexpected GPUI group")
    source = doc.get("fixture")
    if (not isinstance(source, dict) or not set(SOURCES).issubset(source)
            or any(type(source[key]) is not int or source[key] <= 0 for key in SOURCES[1:-1])
            or not source["codepoints"] <= source["utf8_bytes"] <= 4 * source["codepoints"]
            or not isinstance(source["sha256"], str) or not re.fullmatch("[a-f0-9]{64}", source["sha256"])
            or source["articles"] != articles
            or articles is not None and (type(source["articles"]) is not int
                                         or source["nodes"] != 1 + 13 * articles or source["depth"] != 4)):
        raise ValueError("invalid input identity")
    if group in STRUCTURAL:
        if (articles is None or doc.get("page_rows") != (12 if group == "article" else source["nodes"])
                or not isinstance(doc.get("target_sha256"), str)
                or not re.fullmatch("[a-f0-9]{64}", doc["target_sha256"])):
            raise ValueError("wrong structural target")
    if group != "io":
        if (doc.get("document_state") != state or doc.get("pending_changes") != 0
                or doc.get("edit_row") != STRUCTURAL.get(group, 0 if articles is None else 3)
                or type(doc.get("heap_after_open")) is not int or doc["heap_after_open"] < 0):
            raise ValueError("unmatched editor state")
        check_sample(doc.get("open"), "open", ("load_snapshot" if state == "opened" else "import_text",
                                                "open_view", "frame" if host == "rune" else "draw"))
    if group == "query":
        hits = doc.get("text_matches")
        if (not isinstance(hits, list) or len(hits) != 2
                or any(type(count) is not int or count < 1 or count > source["nodes"] for count in hits)
                or articles is not None and hits != [articles * 2, articles]):
            raise ValueError("incorrect search results")
    if group == "io":
        digest = doc.get("export_sha256", source["sha256"] if host == "gpui" and articles is not None else None)
        if (not isinstance(digest, str) or not re.fullmatch("[a-f0-9]{64}", digest)
                or articles is not None and source["sha256"] != digest):
            raise ValueError("invalid Markdown export")
    rounds = doc.get("rounds")
    if (not isinstance(rounds, list) or len(rounds) != 1 + runs + warmup
            or any(not isinstance(batch, list) or not batch or not all(isinstance(s, dict) for s in batch) for batch in rounds)):
        raise ValueError("missing measurements")
    names = event_names(group, doc)
    for batch in rounds:
        if len(batch) != len(names):
            raise ValueError("event count changed")
        for sample, name in zip(batch, names):
            check_sample(sample, name, phases_for(host, group, name))
    summary = {}
    for name in dict.fromkeys(names):
        first = rounds[0][names.index(name)]
        warm = [s for batch in rounds[1 + warmup:] for s in batch if s["action"] == name]
        summary[name] = {"total": timings(first["total_ns"], [s["total_ns"] for s in warm])}
        for phase, duration in first["phases_ns"].items():
            summary[name][phase] = timings(duration, [s["phases_ns"][phase] for s in warm])
    keep = ("open", "text_matches", "export_sha256", "heap_after_open", "heap_after_rounds", "wide_siblings")
    return {**{key: doc[key] for key in keep if key in doc}, "measurements": summary}


def compare_group(group, docs, report, args):
    expected = ("gpui", "rune") if group in PAIRED else ("rune",)
    if set(docs) != set(expected):
        raise ValueError(f"missing editor for {group}")
    results = {}
    for host in expected:
        doc = docs[host]
        results[host] = analyze(host, group, doc, args.runs, args.warmup, args.steps, args.state, args.articles)
        source = {k: doc["fixture"][k] for k in SOURCES}
        if report.setdefault("fixture", source) != source:
            raise ValueError(f"{group}: different document or shape")
        if args.markdown and report["input_sha256"] != source["sha256"]:
            raise ValueError("trace does not match the requested file")
        if group in STRUCTURAL and report.setdefault("target_sha256", doc["target_sha256"]) != doc["target_sha256"]:
            raise ValueError("structural edits targeted different leaves")
    if group == "query" and docs["gpui"]["text_matches"] != docs["rune"]["text_matches"]:
        raise ValueError("search results differ")
    if group == "io" and args.markdown and docs["gpui"]["export_sha256"] != docs["rune"]["export_sha256"]:
        raise ValueError("exported Markdown differs")
    return results


def read_doc(path, host):
    def decode(data):
        return json.loads(data, object_pairs_hook=journeys._unique_fields)
    content = path.read_text(encoding="utf-8")
    if host == "rune":
        return decode(content)
    header, *rounds = map(decode, content.splitlines())
    return dict(header, rounds=rounds)

def measure(binary, host, group, folder, args):
    env = {k: v for k, v in os.environ.items() if not k.startswith("FLOWIE_BENCH_")}
    env.update(FLOWIE_DB=str(folder / "gpui.sqlite"), FLOWIE_RUNE_DB=str(folder / "rune.sqlite"))
    if host == "gpui":
        cmd = [binary, "journeys", group]
        cmd.extend(["--markdown", args.markdown] if args.markdown else [str(args.articles)])
        cmd.append(str(1 + args.runs + args.warmup))
        if args.markdown or group != "io":
            cmd.append(args.state)
        path = folder / f"gpui-{group}.jsonl"
        with path.open("xb") as output:
            run(*cmd, env=env, stdout=output, cwd=ROOT)
    else:
        path = folder / f"rune-{group}.json"
        env.update(FLOWIE_BENCH_GROUP=group, FLOWIE_BENCH_STATE=args.state, FLOWIE_BENCH_OUTPUT=str(path),
                   FLOWIE_BENCH_WARMUP=str(args.warmup), FLOWIE_BENCH_SAMPLES=str(args.runs),
                   FLOWIE_BENCH_SCROLL_STEPS=str(args.steps))
        if args.markdown:
            env["FLOWIE_BENCH_MARKDOWN"] = str(args.markdown)
        else:
            env["FLOWIE_BENCH_ARTICLES"] = str(args.articles)
        run(binary, "bench::journeys", "--exact", "--ignored", "--nocapture", "--test-threads=1",
            env=env, cwd=ROOT, stdout=subprocess.DEVNULL)
    return read_doc(path, host)


def render(report):
    f = report["fixture"]
    lines = [
        "# Flowie · Rune / GPUI", "",
        f"{f['nodes']:,} nodes · {f['utf8_bytes']:,} UTF-8 bytes · {report['state']} · 1280 × 800",
        f" · `{report['revision'][:12]}`{' (dirty)' if report['dirty'] else ''}",
        "", f"{report['runs']} measured rounds after first use and {report['warmup']} warm-ups.",
        "GPUI measures model actions through headless draw. Rune measures input or commands through its first frame.",
        "Neither includes OS input latency or display presentation. Ratios compare Rune time to GPUI time.",
        "Single-host actions have no ratio. Timings are milliseconds. Tails require 20 (P95) or 100 (P99) observations.",
        "", "| Action | Host | First | P50 | P95 | P99 | N | P50 ratio |",
        "|:--|:--|--:|--:|--:|--:|--:|--:|",
    ]
    for group_name, group in report["groups"].items():
        for action in group["rune"]["measurements"]:
            label = f"{group_name}.{action}" if group_name in STRUCTURAL else action
            baseline = None
            for host, data in group.items():
                t = data["measurements"][action]["total"]
                if host == "gpui":
                    baseline = t["p50_ms"]
                ratio = f'{t["p50_ms"]/baseline:.2f}×' if host == "rune" and baseline else "—"
                p95 = f'{t["p95_ms"]:.3f}' if t["n"] >= 20 else "—"
                p99 = f'{t["p99_ms"]:.3f}' if t["n"] >= 100 else "—"
                lines.append(f'| {label} | {host} | {t["first_ms"]:.3f} | {t["p50_ms"]:.3f} | {p95} | {p99} | {t["n"]} | {ratio} |')
    lines += ["", "## Open", "",
              "Single observation per process. Heap is additional live Rust allocation after opening the document.",
              "It excludes the input string and does not measure peak working set or GPU memory.", "",
              "| Group | Host | Open (ms) | Live heap (MiB) |", "|:--|:--|--:|--:|"]
    for name, group in report["groups"].items():
        for host, data in group.items():
            if "open" in data:
                lines.append(f'| {name} | {host} | {data["open"]["total_ns"]/1e6:.2f} | {data["heap_after_open"]/2**20:.1f} |')
    return "\n".join(lines) + "\n"


def compare(args, binaries):
    args.out.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="rune-", dir=args.out)).resolve()
    print(f"Report: {out}", flush=True)
    report = {"schema": "flowie.editor-comparison.v1", "started_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
              "revision": journeys.command("git", "rev-parse", "HEAD"),
              "dirty": bool(journeys.command("git", "status", "--porcelain")),
              "os": platform.platform(), "arch": platform.machine(), "cpu": platform.processor(),
              "profile_overrides": {k: v for k, v in os.environ.items()
                                    if k in ("CARGO_PROFILE_RELEASE_LTO", "CARGO_PROFILE_RELEASE_OPT_LEVEL",
                                             "CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "CARGO_PROFILE_RELEASE_STRIP")},
              "binary_sha256": {k: describe(path)["sha256"] for k, path in binaries.items()},
              "state": args.state, "warmup": args.warmup, "runs": args.runs, "steps": args.steps,
              "groups": {}}
    if args.markdown:
        report["input_sha256"] = describe(args.markdown)["sha256"]
    for group in args.focus:
        docs = {}
        for host in ("gpui", "rune") if group in PAIRED else ("rune",):
            print(f"{group} · {host}", flush=True)
            docs[host] = measure(binaries[host], host, group, out, args)
        report["groups"][group] = compare_group(group, docs, report, args)
    (out / "summary.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    text = render(report)
    (out / "summary.md").write_text(text, encoding="utf-8")
    print(text)
    return out


def options(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--articles", type=int)
    source.add_argument("--markdown", type=Path, help="UTF-8 outline with at least one searchable term")
    parser.add_argument("--focus", nargs="+", choices=GROUPS,
                        help="structure and article require the seeded outline")
    parser.add_argument("--state", choices=("opened", "imported"), default="opened")
    parser.add_argument("--runs", type=int, default=20)
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--steps", type=int, default=32, help="wheel events per scroll round")
    parser.add_argument("--out", type=Path, default=ROOT / "target/bench-data/results")
    args = parser.parse_args(argv)
    if args.focus is None:
        args.focus = [g for g in GROUPS if not args.markdown or g not in STRUCTURAL]
    if args.markdown and set(args.focus).intersection(STRUCTURAL):
        parser.error("structure and article require the seeded outline")
    if not 1 <= args.runs <= 1000 or not 0 <= args.warmup <= 100 or not 1 <= args.steps <= 1000:
        parser.error("use 1–1000 runs, 0–100 warm-ups and 1–1000 steps")
    if len(set(args.focus)) != len(args.focus):
        parser.error("each group can only run once")
    if args.markdown:
        args.markdown = args.markdown.resolve()
        if not args.markdown.is_file():
            parser.error("missing Markdown file")
    elif args.articles is None:
        args.articles = 19000
    elif not 315 <= args.articles <= 100000:
        parser.error("use 315–100000 articles")
    return args


def main():
    args = options()
    binaries = {"rune": build_rune()}
    if any(group in PAIRED for group in args.focus):
        binaries["gpui"] = build_bench()
    compare(args, binaries)


if __name__ == "__main__":
    main()
