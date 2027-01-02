"""Offline contract tests for release entrypoints (cargo, git, gh and curl are mocked)."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
SHA = "a" * 40
RELEASES = [[
    {"tag_name": "v1.3.0", "draft": False, "prerelease": False},
    {"tag_name": "v1.4.0-rc.2", "draft": False, "prerelease": True},
    {"tag_name": "v1.4.0-rc.10", "draft": False, "prerelease": True},
    {"tag_name": "v9.0.0", "draft": True, "prerelease": False},
]]

MOCK = """#!/usr/bin/env python3
import json, os, pathlib, sys
name = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
item = {"command": name, "args": args}
if name == "cargo" and os.environ.get("APPIMAGETOOL"):
    item["appimagetool"] = os.environ["APPIMAGETOOL"]
    item["version"] = os.environ["FLOWIE_VERSION"]
if name == "sha256sum":
    item["stdin"] = sys.stdin.read()
with open(os.environ["DEVOPS_TEST_LOG"], "a") as f: f.write(json.dumps(item) + "\\n")
if name == "git":
    print("42")
elif name == "cargo" and args[:2] == ["xtask", "check-notes"]:
    print("1.3.1" if "--print-version" in args else "Release notes")
elif name == "gh" and args[0] == "api":
    print(os.environ["DEVOPS_TEST_RELEASES"])
elif name == "gh" and args[:2] == ["release", "view"]:
    if "isDraft" in args:
        state = os.environ["DEVOPS_TEST_DRAFT"]
        if state == "missing": sys.exit(1)
        print(state)
    else:
        print("https://example.invalid/release")
elif name == "gh" and args[:2] == ["release", "download"]:
    pathlib.Path(args[args.index("--dir") + 1], "SHA256SUMS.txt").write_text("fixture")
elif name == "curl":
    pathlib.Path(args[args.index("-o") + 1]).write_text("fixture")
"""


class ReleaseWorkflowTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.scripts = self.root / "scripts/devops/release"
        shutil.copytree(HERE, self.scripts)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        for name in ("cargo", "git", "gh", "curl", "sha256sum"):
            path = self.bin / name
            path.write_text(MOCK)
            path.chmod(0o755)
        self.runner = self.root / "runner"
        self.runner.mkdir()
        self.dist = self.root / "dist"
        self.dist.mkdir()
        (self.dist / "Flowie-test.dmg").write_bytes(b"fixture")
        (self.dist / "SHA256SUMS.txt").write_text("fixture")
        self.output = self.root / "output"
        self.summary = self.root / "summary"
        self.log = self.root / "log"
        self.env = {
            **os.environ,
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
            "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": "v1.3.1",
            "GITHUB_REF": "refs/tags/v1.3.1", "GITHUB_EVENT_NAME": "push",
            "GITHUB_SHA": SHA, "GITHUB_RUN_NUMBER": "17", "GITHUB_RUN_ATTEMPT": "2",
            "GITHUB_REPOSITORY": "wesleyel/flowie",
            "GITHUB_OUTPUT": str(self.output), "GITHUB_STEP_SUMMARY": str(self.summary),
            "RUNNER_TEMP": str(self.runner), "VERSION": "1.3.1", "NIGHTLY_REQUESTED": "false",
            "DEVOPS_TEST_LOG": str(self.log),
            "DEVOPS_TEST_RELEASES": json.dumps(RELEASES), "DEVOPS_TEST_DRAFT": "missing",
        }

    def run_script(self, script, *args, expected=0, **overrides):
        self.log.write_text("")
        self.output.write_text("")
        self.summary.write_text("")
        result = subprocess.run(["bash", str(self.scripts / script), *args],
                                env={**self.env, **overrides}, cwd=self.root.parent,
                                text=True, capture_output=True)
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def outputs(self):
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def gh_calls(self, log, subcommand):
        return [i["args"] for i in log if i["command"] == "gh" and i["args"][:2] == ["release", subcommand]]

    def test_resolve_stable_rc_and_test_package(self):
        self.run_script("resolve.sh")
        self.assertEqual(self.outputs(), {"marketing": "1.3.1", "build_number": "42", "release": "true", "nightly": "false", "version": "1.3.1"})
        self.run_script("resolve.sh", GITHUB_REF_NAME="v1.4.0-rc.10", GITHUB_REF="refs/tags/v1.4.0-rc.10")
        self.assertEqual(self.outputs()["version"], "1.4.0-rc.10")
        self.run_script("resolve.sh", GITHUB_REF_TYPE="branch", GITHUB_REF="refs/heads/main", GITHUB_EVENT_NAME="workflow_dispatch")
        self.assertEqual(self.outputs()["version"], "1.3.1-test.aaaaaaaa")
        self.assertEqual(self.outputs()["release"], "false")

    def test_nightly_is_staging_only_from_main(self):
        fields = {"GITHUB_REF_TYPE": "branch", "GITHUB_REF": "refs/heads/main",
                  "GITHUB_EVENT_NAME": "schedule", "NIGHTLY_REQUESTED": "true"}
        self.run_script("resolve.sh", **fields)
        result = self.outputs()
        self.assertEqual(result["release"], "false")
        self.assertEqual(result["nightly"], "true")
        self.assertRegex(result["version"], r"^1\.3\.1-nightly\.\d{8}\.17\.2$")
        fields["GITHUB_REF"] = "refs/heads/feature"
        self.run_script("resolve.sh", expected=1, **fields)
        self.run_script("resolve.sh", expected=1, GITHUB_REF_NAME="v1.3.2-beta.1", GITHUB_REF="refs/tags/v1.3.2-beta.1")

    def test_publish_chooses_latest_stable_and_never_mutates_existing_final(self):
        log = self.run_script("publish-github.sh")
        self.assertIn("--draft", self.gh_calls(log, "create")[0])
        self.assertIn("--prerelease=false", self.gh_calls(log, "create")[0])
        self.assertIn("--latest", self.gh_calls(log, "edit")[0])
        self.assertIn("--clobber", self.gh_calls(log, "upload")[0])
        log = self.run_script("publish-github.sh", DEVOPS_TEST_DRAFT="false")
        for kind in ("create", "upload", "edit"):
            self.assertEqual(self.gh_calls(log, kind), [])

    def test_publish_rc_and_older_stable_never_move_latest(self):
        log = self.run_script("publish-github.sh", VERSION="1.4.0-rc.10",
                              GITHUB_REF_NAME="v1.4.0-rc.10", GITHUB_REF="refs/tags/v1.4.0-rc.10")
        self.assertIn("--prerelease=true", self.gh_calls(log, "edit")[0])
        self.assertIn("--latest=false", self.gh_calls(log, "edit")[0])
        log = self.run_script("publish-github.sh", VERSION="1.2.9",
                              GITHUB_REF_NAME="v1.2.9", GITHUB_REF="refs/tags/v1.2.9")
        self.assertIn("--latest=false", self.gh_calls(log, "edit")[0])

    def test_publication_is_tag_only_and_version_matched(self):
        for script in ("publish-github.sh", "resolve-homebrew.sh", "update-homebrew.sh"):
            args = ["rc"] if script == "update-homebrew.sh" else []
            log = self.run_script(script, *args, expected=1, GITHUB_EVENT_NAME="pull_request")
            self.assertFalse(log)
        log = self.run_script("publish-github.sh", expected=1, VERSION="1.3.2")
        self.assertFalse(log)

    def test_homebrew_heads_and_cask_commands_are_independent(self):
        log = self.run_script("resolve-homebrew.sh")
        self.assertEqual(self.outputs(), {"stable": "1.3.0", "rc": "1.4.0-rc.10"})
        self.assertEqual(len(self.gh_calls(log, "download")), 2)
        for lane, cask, version in (("stable", "flowie", "1.3.0"), ("rc", "flowie@rc", "1.4.0-rc.10")):
            log = self.run_script("update-homebrew.sh", lane, VERSION=version)
            self.assertEqual(log[-1]["args"], ["xtask", "tap-update", version,
                str(self.runner / lane / "SHA256SUMS.txt"), cask])

    def test_native_packaging_invokes_xtask_and_pins_appimagetool(self):
        log = self.run_script("package-macos.sh", FLOWIE_MACOS_TARGET="aarch64-apple-darwin", FLOWIE_MACOS_ARCH="arm64")
        self.assertIn("macos-arm64", log[-1]["args"])
        self.run_script("package-macos.sh", expected=1, FLOWIE_MACOS_TARGET="x86_64-apple-darwin", FLOWIE_MACOS_ARCH="arm64")
        log = self.run_script("package-linux.sh", FLOWIE_VERSION="1.3.1")
        self.assertIn("appimagetool-x86_64.AppImage", log[0]["args"][-1])
        self.assertTrue(log[1]["stdin"].startswith("ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"))
        self.assertEqual(log[-1]["version"], "1.3.1")
        self.assertIn("linux-x64", log[-1]["args"])


if __name__ == "__main__":
    unittest.main()
