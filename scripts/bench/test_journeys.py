"""Offline unit checks. No Rust build, GPUI window, or performance measurements."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from . import bench_support, journeys
else:
    import bench_support
    import journeys


def fixture(focus="edit"):
    head = {"focus": focus, "debug_assertions": True,
            "fixture": {"articles": 315, "nodes": 4096, "depth": 4, "utf8_bytes": 2048,
                        "codepoints": 1024, "sha256": "a" * 64}}
    rounds = []
    for ns in [1000, 900, 1, 2]:
        batch = []
        for action in journeys.GROUPS[focus][1]:
            phases = dict.fromkeys(journeys.ACTIONS[action][1], ns)
            batch.append({"action": action, "phases_ns": phases, "total_ns": sum(phases.values())})
        rounds.append(batch)
    return [head, *rounds]


class Journeys(unittest.TestCase):
    def read(self, rows, focus="edit"):
        return self.read_jsonl("".join(json.dumps(r) + "\n" for r in rows), focus)

    def read_jsonl(self, text, focus="edit"):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "trace.jsonl"
            path.write_text(text)
            return journeys.read_trace(path, focus, 315, 1, 2)[2]

    def test_reject_duplicate_keys_even_when_last_value_is_valid(self):
        lines = [json.dumps(row) for row in fixture()]
        for index, key in [(0, "nodes"), (1, "action"), (2, "apply"), (3, "total_ns")]:
            with self.subTest(key=key):
                bad = lines.copy()
                token = f'"{key}":'
                bad[index] = bad[index].replace(token, f"{token} null, {token}", 1)
                with self.assertRaises(ValueError):
                    self.read_jsonl("\n".join(bad))

    def test_reject_invalid_trace_metadata(self):
        for key, value in [("articles", 315.0), ("nodes", 4096.0), ("depth", 4.0),
                           ("utf8_bytes", 2048.5), ("codepoints", True), ("utf8_bytes", 4097)]:
            with self.subTest(key=key, value=value):
                rows = fixture()
                rows[0]["fixture"][key] = value
                with self.assertRaises(ValueError):
                    self.read(rows)
        rows = fixture()
        rows[0]["debug_assertions"] = 0  # 0 == False, but this is not a build flag.
        with self.assertRaises(ValueError):
            self.read(rows)

    def test_discard_first_and_warmup_nearest_rank(self):
        self.assertEqual(journeys.stats([777, 666, *range(1, 21)], 1),
                         {"first_ms": 777e-6, "p50_ms": 10.5e-6, "p95_ms": 19e-6, "n": 20})

    def test_seven_actions_in_separate_groups(self):
        groups = {k: self.read(fixture(k), k) for k in journeys.GROUPS}
        self.assertEqual([list(g) for g in groups.values()],
                         [["type", "fold", "unfold"], ["find", "narrow"], ["import", "export"]])
        self.assertEqual(groups["io"]["import"]["total"]["p50_ms"], 10.5e-6)
        self.assertEqual(groups["io"]["export"]["total"]["p95_ms"], 10e-6)

    def test_import_timing_note_only_in_file_report(self):
        for focus in ("query", "io"):
            rows = fixture(focus)
            report = {"fixture": rows[0]["fixture"], "groups": {focus: self.read(rows, focus)},
                      "machine": {"cpu": "test", "os": "test", "arch": "test"}, "build": "debug",
                      "revision": "a" * 40, "dirty": False, "runs": 2, "warmup": 1}
            before = json.dumps(report)
            md = journeys.render(report)
            self.assertEqual(json.dumps(report), before)
            for note in ("临时批次", "background writer", "fsync"):
                self.assertEqual(note in md, focus == "io", note)

    def test_total_is_not_sum_of_percentiles(self):
        rows = fixture()
        for batch, pair in zip(rows[-2:], [(100, 1), (1, 100)]):
            batch[0].update(phases_ns=dict(zip(["apply", "draw"], pair)), total_ns=101)
        t = self.read(rows)["type"]
        self.assertEqual(t["total"]["p95_ms"], 101e-6)
        self.assertNotEqual(t["total"]["p95_ms"], t["apply"]["p95_ms"] + t["draw"]["p95_ms"])

    def test_reject_truncated_or_invalid_data_including_warmups(self):
        bad = [lambda r: r.pop(), lambda r: r[0]["fixture"].update(nodes=4095),
               lambda r: r[1].reverse(), lambda r: r[2][1].update(total_ns=123),
               lambda r: r[3][0]["phases_ns"].update(apply=-1, draw=3),
               lambda r: r[4][0]["phases_ns"].update(extra=0)]
        for mutate in bad:
            rows = fixture()
            mutate(rows)
            with self.assertRaises(ValueError):
                self.read(rows)

    @patch.object(bench_support, "run")
    def test_existing_build_is_release_and_locked(self, run):
        run.return_value.stdout = json.dumps({"reason": "compiler-artifact", "target": {"name": "super_outline"},
                                             "executable": "/fake/super_outline"})
        self.assertEqual(bench_support.build_bench(), Path("/fake/super_outline"))
        self.assertEqual(run.call_args.args[:4], ("cargo", "build", "--release", "--locked"))
        bench_support.build_bench(release=False)
        self.assertNotIn("--release", run.call_args.args)
        self.assertIn("--locked", run.call_args.args)


if __name__ == "__main__":
    unittest.main()
