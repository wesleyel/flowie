"""Offline checks for pairing the two desktop traces."""
from copy import deepcopy
from types import SimpleNamespace
import unittest

if __package__:
    from . import rune
else:
    import rune


def sample(name, phases, ns):
    return {"action": name, "total_ns": ns * len(phases), "phases_ns": dict.fromkeys(phases, ns)}


def traces(group, real=False):
    options = SimpleNamespace(articles=None if real else 315, state="opened", runs=2, warmup=1,
                              steps=2, markdown=real)
    fixture = dict(articles=options.articles, nodes=4096, depth=4, utf8_bytes=4096, codepoints=4000, sha256="a" * 64)
    docs = {}
    for host in ("gpui", "rune") if group in rune.journeys.GROUPS else ("rune",):
        doc = dict(schema="flowie.rune.journeys.v1", focus=group, group=group, debug_assertions=False,
                   fixture=fixture.copy(), heap_after_open=15, text_matches=[630, 315], export_sha256="a" * 64,
                   pending_changes=0, document_state="opened", samples=2, warmup=1, edit_row=0 if real else 3,
                   window=[1280, 800], scroll_steps=2)
        doc["open"] = sample("open", ("load_snapshot", "open_view", "frame" if host == "rune" else "draw"), 1)
        names = rune.event_names(group, doc)
        doc["rounds"] = [[sample(n, rune.phases_for(host, group, n), t) for n in names]
                         for t in (10_000_000, 30_000_000, 1_000_000, 2_000_000)]
        docs[host] = doc
    return docs, options


class Comparison(unittest.TestCase):
    def test_median_and_tails_exclude_first_and_warmup(self):
        docs, args = traces("edit")
        compared = rune.compare_group("edit", docs, {}, args)
        for editor in compared.values():
            self.assertEqual(editor["measurements"]["type"]["total"],
                             dict(first_ms=20, p50_ms=3, p95_ms=4, p99_ms=4, n=2))

    def test_repeated_events_in_one_round(self):
        docs, args = traces("scroll")
        timings = rune.compare_group("scroll", docs, {}, args)["rune"]["measurements"]
        self.assertEqual(timings["scroll"]["total"]["n"], 4)
        self.assertEqual(timings["jump"]["total"]["n"], 2)

    def test_reject_mixed_state_different_content_and_skipped_events(self):
        docs, args = traces("edit")
        for mutate in (
            lambda d: d.update(pending_changes=1),
            lambda d: d.update(document_state="imported"),
            lambda d: d.update(debug_assertions=True),
            lambda d: d.update(edit_row=0),
            lambda d: d["fixture"].update(sha256="b" * 64),
            lambda d: d["rounds"][1][1].update(total_ns=0),
            lambda d: d["rounds"][1].pop(),
            lambda d: d["rounds"].pop(),
            lambda d: d["open"]["phases_ns"].update(frame=True),
        ):
            bad = deepcopy(docs)
            mutate(bad["rune"])
            with self.assertRaises(ValueError):
                rune.compare_group("edit", bad, {}, args)

    def test_reject_wrong_hit_counts_and_export(self):
        for focus, field, value in [("query", "text_matches", [631, 300]), ("io", "export_sha256", "b" * 64)]:
            docs, args = traces(focus, True)
            with self.assertRaises(ValueError):
                rune.compare_group(focus, docs, {"input_sha256": "c" * 64}, args)
            docs["rune"][field] = value
            with self.assertRaises(ValueError):
                rune.compare_group(focus, docs, {"input_sha256": "a" * 64}, args)

    def test_legacy_io_has_no_startup_and_hashes_round_trip(self):
        docs, args = traces("io")
        docs["gpui"].pop("export_sha256")
        del docs["gpui"]["open"]
        self.assertIn("import", rune.compare_group("io", docs, {}, args)["gpui"]["measurements"])


if __name__ == "__main__":
    unittest.main()
