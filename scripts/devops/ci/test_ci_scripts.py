"""Offline contract checks for CI scripts (no network or real cargo invocations)."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


class CiScripts(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.env = os.environ.copy()
        self.env["PATH"] = f"{self.tmp}{os.pathsep}{self.env['PATH']}"
        self.env["LOG"] = str(self.tmp / "calls")
        self.env["GITHUB_OUTPUT"] = str(self.tmp / "output")

    def mock(self, name, source):
        path = self.tmp / name
        path.write_text("#!/usr/bin/env bash\nset -eu\n" + source + "\n")
        path.chmod(0o755)

    def run_script(self, script, *args):
        return subprocess.run(
            ["bash", str(HERE / script), *args], cwd=self.tmp, env=self.env,
            text=True, capture_output=True, timeout=20,
        )

    def calls(self):
        return (self.tmp / "calls").read_text().splitlines()

    @unittest.skipUnless(shutil.which("node"), "Node.js not installed")
    def test_playwright_version_and_invalid_versions(self):
        lockfile = self.tmp / "package-lock.json"
        lockfile.write_text(json.dumps({"packages": {"node_modules/@playwright/test": {"version": "1.56.0"}}}))
        result = self.run_script("playwright-version.sh", str(lockfile))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.tmp / "output").read_text(), "version=1.56.0\n")
        for invalid in ("", "1.56.0\nextra=bad", None):
            with self.subTest(version=invalid):
                lockfile.write_text(json.dumps({"packages": {"node_modules/@playwright/test": {"version": invalid}}}))
                result = self.run_script("playwright-version.sh", str(lockfile))
                self.assertNotEqual(result.returncode, 0)
        self.assertEqual((self.tmp / "output").read_text(), "version=1.56.0\n")

    def test_playwright_retry_bound_and_working_directory(self):
        self.mock("npx", 'printf "npx %s in %s\\n" "$*" "$PWD" >> "$LOG"\n[[ $(grep -c "^npx" "$LOG") -ge "$SUCCESS_AFTER" ]]')
        self.mock("sleep", 'echo "sleep $*" >> "$LOG"')
        for tries, exit_code in ((2, 0), (4, 1)):
            with self.subTest(success_after=tries):
                (self.tmp / "calls").write_text("")
                self.env["SUCCESS_AFTER"] = str(tries)
                result = self.run_script("playwright-install.sh")
                self.assertEqual(result.returncode, exit_code, result.stderr)
                expected = []
                for index in range(min(tries, 3)):
                    if index:
                        expected.append("sleep 10")
                    expected.append(f"npx playwright install --with-deps chromium in {ROOT / 'web'}")
                self.assertEqual(self.calls(), expected)

    def test_standalone_matrix_commands(self):
        self.mock("cargo", 'echo "$*" >> "$LOG"')
        result = self.run_script("check-standalone-crates.sh")
        self.assertEqual(result.returncode, 0, result.stderr)
        crates = "-p midrank -p mathglyph -p outlinemd -p scrollmap -p treeloom"
        self.assertEqual(self.calls(), [
            f"nextest run --no-fail-fast --locked {crates} --no-default-features",
            f"nextest run --no-fail-fast --locked {crates} --all-features",
            f"test --doc --locked {crates} --all-features",
        ])

    def test_apple_commands_and_failure_short_circuit(self):
        self.mock("cargo", 'echo "$*" >> "$LOG"')
        result = self.run_script("check-apple-ffi.sh")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls(), [
            "clippy --locked -p flowie-ffi --lib --tests -- -D warnings",
            "nextest run --no-fail-fast --locked -p flowie-ffi",
        ])
        (self.tmp / "calls").write_text("")
        self.mock("cargo", 'echo "$*" >> "$LOG"\nexit 42')
        result = self.run_script("check-apple-ffi.sh")
        self.assertEqual(result.returncode, 42)
        self.assertEqual(len(self.calls()), 1)

    def test_ci_gate(self):
        self.env.update(RESULT_LINT="success", RESULT_WEB="skipped",
                        RESULT_LINUX="success", RESULT_WINDOWS="skipped",
                        RESULT_MACOS="success")
        self.assertEqual(self.run_script("verify-job-results.sh").returncode, 0)
        self.env.update(RESULT_WEB="failure", RESULT_WINDOWS="cancelled")
        result = self.run_script("verify-job-results.sh")
        self.assertEqual(result.returncode, 1)
        self.assertIn("Job 'web' ended with status 'failure'", result.stderr)
        self.assertIn("Job 'test-windows' ended with status 'cancelled'", result.stderr)
        self.assertIn("test-macos: success", result.stdout)

    def test_workflow_tracks_relocated_inputs(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        for job, patterns in {
            "linux_all": ("scripts/devops/shared/linux-deps.sh", "scripts/devops/ci/check-standalone-crates.sh"),
            "crates_io": ("scripts/devops/ci/check-standalone-crates.sh",),
            "apple": ("scripts/devops/ci/check-apple-ffi.sh",),
            "web": ("scripts/devops/ci/playwright-*.sh", "scripts/devops/web/about.*"),
            "gpui_patches": ("scripts/devops/ci/check-gpui-patches.sh",),
        }.items():
            block = re.search(rf"^ {{12}}{job}:\n((?: {{14}}- .*\n)+)", workflow, re.M)
            self.assertIsNotNone(block, job)
            for pattern in patterns:
                self.assertIn(f"'{pattern}'", block[1])
        self.assertNotRegex(workflow, re.compile(r"^\s+run: \|", re.M))


if __name__ == "__main__":
    unittest.main()
