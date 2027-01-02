"""Offline crate release checks; no real cargo or gh calls are made."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

CRATES = Path(__file__).resolve().parent


class TestCratesPipeline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.log = self.root / "calls"
        self.output = self.root / "output"
        self.summary = self.root / "summary"
        self.output.touch()
        self.summary.touch()
        mock = '''#!/usr/bin/env python3
import os, sys, json, pathlib
tool = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
with open(os.environ["CALL_LOG"], "a") as f:
    f.write(json.dumps([tool, *args]) + "\\n")
if tool == "cargo":
    if args[:3] == ["xtask", "crate", "version"]:
        print(os.environ.get("MANIFEST_VERSION", "1.2.3"))
    elif args[:3] == ["xtask", "crate", "notes"]:
        print("Release notes")
    elif args[0] == "publish":
        sys.exit(0 if os.environ.get("CARGO_REGISTRY_TOKEN") == os.environ.get("EXPECTED_TOKEN") else 12)
elif tool == "gh" and args[:2] == ["release", "view"]:
    if "--json" in args:
        print("https://example.invalid/release")
    else:
        sys.exit(int(os.environ.get("VIEW_STATUS", "0")))
'''
        for tool in ("cargo", "gh"):
            path = self.root / tool
            path.write_text(mock)
            path.chmod(0o755)
        self.env = {"PATH": str(self.root) + os.pathsep + os.environ["PATH"],
                    "CALL_LOG": str(self.log), "GITHUB_OUTPUT": str(self.output),
                    "GITHUB_STEP_SUMMARY": str(self.summary), "RUNNER_TEMP": str(self.root),
                    "GITHUB_EVENT_NAME": "workflow_dispatch", "GITHUB_REF_TYPE": "branch",
                    "GITHUB_REF": "refs/heads/main", "INPUT_CRATE": "all",
                    "INPUT_PUBLISH": "false", "CRATE": "midrank", "VERSION": "1.2.3"}

    def execute(self, script, **env):
        return subprocess.run(["bash", str(CRATES / script)], cwd=self.root,
                              env={**self.env, **env}, capture_output=True, text=True)

    def calls(self):
        return [json.loads(x) for x in self.log.read_text().splitlines()] if self.log.exists() else []

    def tag(self, tag):
        return self.execute("resolve.sh", GITHUB_EVENT_NAME="push", GITHUB_REF_TYPE="tag",
                            GITHUB_REF_NAME=tag, GITHUB_REF=f"refs/tags/{tag}")

    def test_resolve_tag(self):
        self.assertEqual(self.tag("midrank-v1.2.3").returncode, 0)
        self.assertEqual(self.output.read_text(), "crates=midrank\ncrate=midrank\nversion=1.2.3\n")
        self.assertEqual(self.calls(), [["cargo", "xtask", "crate", "version", "midrank"],
                                        ["cargo", "xtask", "crate", "notes", "midrank", "1.2.3"]])

    def test_reject_mismatch(self):
        self.assertNotEqual(self.tag("midrank-v1.2.4").returncode, 0)
        self.assertEqual(self.output.read_text(), "")

    def test_reject_unknown(self):
        self.assertNotEqual(self.tag("unknown-v1.2.3").returncode, 0)
        self.assertEqual(self.calls(), [])

    def test_manual_all(self):
        self.assertEqual(self.execute("resolve.sh").returncode, 0)
        self.assertIn("crates=midrank mathglyph outlinemd scrollmap treeloom\n", self.output.read_text())

    def test_block_manual_publish_all_or_non_main(self):
        self.assertNotEqual(self.execute("resolve.sh", INPUT_PUBLISH="true").returncode, 0)
        self.assertNotEqual(self.execute("resolve.sh", INPUT_PUBLISH="true",
                                        INPUT_CRATE="mathglyph", GITHUB_REF="refs/heads/feature").returncode, 0)
        self.assertEqual(self.calls(), [])

    def test_manual_single_publish_notes(self):
        self.assertEqual(self.execute("resolve.sh", INPUT_CRATE="scrollmap", INPUT_PUBLISH="true").returncode, 0)
        self.assertIn(["cargo", "xtask", "crate", "notes", "scrollmap", "1.2.3"], self.calls())

    def test_verification_array(self):
        self.assertEqual(self.execute("verify.sh", TARGET_CRATES="midrank mathglyph").returncode, 0)
        self.assertEqual(self.calls(), [["cargo", "xtask", "crate", "check", "midrank", "mathglyph"]])

    def test_secret_check_only_boolean(self):
        res = self.execute("check-token.sh", LEGACY_TOKEN="fixture-legacy")
        self.assertEqual(res.returncode, 0)
        self.assertEqual(self.output.read_text(), "has_secret=true\n")
        self.assertNotIn("fixture-legacy", res.stdout + res.stderr)
        self.assertEqual(self.execute("check-token.sh").returncode, 0)
        self.assertTrue(self.output.read_text().endswith("has_secret=false\n"))

    def test_token_precedence(self):
        self.assertNotEqual(self.execute("publish.sh").returncode, 0)
        self.assertEqual(self.calls(), [])
        for env, selected in [
            ({"CRATES_TOKEN": "modern", "LEGACY_TOKEN": "legacy", "OIDC_TOKEN": "oidc"}, "modern"),
            ({"LEGACY_TOKEN": "legacy", "OIDC_TOKEN": "oidc"}, "legacy"),
            ({"OIDC_TOKEN": "oidc"}, "oidc"),
        ]:
            res = self.execute("publish.sh", EXPECTED_TOKEN=selected, **env)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertNotIn(selected, res.stdout + res.stderr)
        self.assertEqual(self.calls(), [["cargo", "publish", "--locked", "-p", "midrank"]] * 3)

    def test_github_release_existing(self):
        self.assertEqual(self.execute("github-release.sh", GITHUB_REF_NAME="midrank-v1.2.3").returncode, 0)
        self.assertEqual(len(self.calls()), 2)
        self.assertIn("https://example.invalid/release", self.summary.read_text())

    def test_new_rc_release(self):
        res = self.execute("github-release.sh", GITHUB_REF_NAME="midrank-v1.2.3-rc.1",
                           VERSION="1.2.3-rc.1", VIEW_STATUS="1")
        self.assertEqual(res.returncode, 0, res.stderr)
        create = next(x for x in self.calls() if x[:3] == ["gh", "release", "create"])
        for flag in ("--verify-tag", "--latest=false", "--prerelease"):
            self.assertIn(flag, create)
        self.assertEqual((self.root / "notes.md").read_text(), "Release notes\n")


if __name__ == "__main__":
    unittest.main()
