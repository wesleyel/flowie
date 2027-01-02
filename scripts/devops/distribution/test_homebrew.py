"""Exercise the native cask orchestration offline using only fake tools."""
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import distribution as d


SCRIPT = Path(__file__).with_name("homebrew.sh")
TAP = "flowie-ci/distribution"
MOCK = r'''#!/usr/bin/env python3
import json
import os
import shutil
import sys
from pathlib import Path

name = Path(sys.argv[0]).name
args = sys.argv[1:]
log = Path(os.environ["MOCK_CALLS"])
history = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
with log.open("a") as f:
    f.write(json.dumps([name, *args]) + "\n")
root = Path(os.environ["RUNNER_TEMP"])
app = root / "flowie-apps/Flowie.app"
has_trust = os.environ["MOCK_TRUST"] == "yes"
if "HOMEBREW_NO_REQUIRE_TAP_TRUST" in os.environ:
    sys.exit(42)

if name == "ruby":
    sys.exit(0 if args[0] == "-c" and Path(args[1]).is_file() else 1)
if name == "codesign":
    sys.exit(0 if args == ["--verify", "--deep", "--strict", str(app)] and app.is_dir() else 1)

if args == ["commands", "--quiet"]:
    if os.environ["MOCK_COMMANDS_FAIL"] == "yes":
        sys.exit(31)
    print("info\ninstall\nuninstall" + ("\ntrust\nuntrust" if has_trust else ""))
elif args == ["tap-new", "--no-git", "flowie-ci/distribution"]:
    (root / "tap").mkdir()
elif args == ["--repository", "flowie-ci/distribution"]:
    print(root / "tap")
elif args[:2] == ["trust", "--cask"]:
    if not has_trust or args[2] == os.environ["MOCK_TRUST_FAIL"]:
        sys.exit(37)
elif args[:2] == ["info", "--cask"]:
    if has_trust and ["brew", "trust", "--cask", args[2]] not in history:
        sys.exit(38)
elif args[:2] == ["install", "--cask"]:
    if has_trust and ["brew", "trust", "--cask", args[-1]] not in history:
        sys.exit(39)
    binary = app / "Contents/MacOS/Flowie"
    binary.parent.mkdir(parents=True)
    binary.write_text(
        "#!/usr/bin/env python3\n"
        "import sys\nsys.stdin.read()\n"
        "print('{\"id\":1,\"result\":{\"protocolVersion\":\"2025-11-25\",\"serverInfo\":{\"name\":\"flowie\"}}}')\n"
        "print('{\"id\":2,\"result\":{}}')\n"
    )
    binary.chmod(0o755)
elif args[:2] == ["uninstall", "--cask"]:
    shutil.rmtree(app)
elif args[:2] == ["untrust", "--cask"]:
    if not has_trust:
        sys.exit(40)
else:
    sys.exit(41)
'''


class HomebrewLifecycle(unittest.TestCase):
    def run_fixture(self, tag, *, trust=True, fail_trust="", fail_commands=False, modify=None):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            d.render(tag, {name: "a" * 64 for name in d.filenames(tag)}, root / "distribution")
            casks = root / "distribution/homebrew/Casks"
            if modify:
                modify(casks)
            commands = root / "bin"
            commands.mkdir()
            for name in ("brew", "ruby", "codesign"):
                tool = commands / name
                tool.write_text(MOCK)
                tool.chmod(0o755)
            log = root / "calls.jsonl"
            env = {**os.environ, "PATH": str(commands) + os.pathsep + os.environ["PATH"],
                   "RUNNER_TEMP": str(root), "VERSION": tag[1:], "CHANNEL": d.release_channel(tag),
                   "MOCK_CALLS": str(log), "MOCK_TRUST": "yes" if trust else "no",
                   "MOCK_TRUST_FAIL": fail_trust, "MOCK_COMMANDS_FAIL": "yes" if fail_commands else "no"}
            env.pop("HOMEBREW_NO_REQUIRE_TAP_TRUST", None)
            result = subprocess.run(["bash", str(SCRIPT)], env=env, text=True, capture_output=True, timeout=30)
            calls = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
            return result, calls

    @staticmethod
    def brew_calls(calls, command):
        return [args[2:] for args in calls if args[:2] == ["brew", command]]

    def test_rc_trusts_only_the_verified_cask_and_untrusts_after_uninstall(self):
        result, calls = self.run_fixture("v1.3.1-rc.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        rc = TAP + "/flowie@rc"
        self.assertEqual(self.brew_calls(calls, "trust"), [["--cask", rc]])
        self.assertEqual(self.brew_calls(calls, "info"), [["--cask", rc]])
        self.assertEqual(self.brew_calls(calls, "untrust"), [["--cask", rc]])
        trust_index = calls.index(["brew", "trust", "--cask", rc])
        info_index = calls.index(["brew", "info", "--cask", rc])
        ruby_index = next(i for i, row in enumerate(calls) if row[:2] == ["ruby", "-c"])
        uninstall_index = calls.index(["brew", "uninstall", "--cask", rc])
        self.assertLess(ruby_index, trust_index)
        self.assertLess(trust_index, info_index)
        self.assertLess(uninstall_index, calls.index(["brew", "untrust", "--cask", rc]))
        install, = self.brew_calls(calls, "install")
        self.assertEqual(install[-1], rc)
        self.assertTrue(any(row[:4] == ["codesign", "--verify", "--deep", "--strict"] for row in calls))
        self.assertIn("Smoke test passed: Flowie", result.stdout)

    def test_stable_trusts_only_both_verified_casks_and_installs_stable(self):
        result, calls = self.run_fixture("v1.3.0")
        self.assertEqual(result.returncode, 0, result.stderr)
        stable, rc = TAP + "/flowie", TAP + "/flowie@rc"
        expected = [["--cask", stable], ["--cask", rc]]
        self.assertEqual(self.brew_calls(calls, "trust"), expected)
        self.assertEqual(self.brew_calls(calls, "info"), expected)
        self.assertEqual(self.brew_calls(calls, "untrust"), expected)
        install, = self.brew_calls(calls, "install")
        self.assertEqual(install[-1], stable)

    def test_older_brew_without_trust_command(self):
        result, calls = self.run_fixture("v1.3.1-rc.1", trust=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.brew_calls(calls, "trust"), [])
        self.assertEqual(self.brew_calls(calls, "untrust"), [])
        self.assertEqual(self.brew_calls(calls, "info"), [["--cask", TAP + "/flowie@rc"]])

    def test_trust_failure_does_not_load_or_install_cask(self):
        result, calls = self.run_fixture("v1.3.1-rc.1", fail_trust=TAP + "/flowie@rc")
        self.assertEqual(result.returncode, 37, result.stderr)
        self.assertEqual(self.brew_calls(calls, "trust"), [["--cask", TAP + "/flowie@rc"]])
        self.assertEqual(self.brew_calls(calls, "info"), [])
        self.assertEqual(self.brew_calls(calls, "install"), [])

    def test_command_detection_failure_is_not_treated_as_older_brew(self):
        result, calls = self.run_fixture("v1.3.1-rc.1", fail_commands=True)
        self.assertEqual(result.returncode, 31, result.stderr)
        self.assertEqual(calls, [["brew", "commands", "--quiet"]])

    def test_unexpected_or_changed_casks_fail_before_granting_trust(self):
        def link_cask(casks):
            original = casks / "flowie@rc.rb"
            target = casks.parent / "elsewhere.rb"
            original.rename(target)
            original.symlink_to(target)

        for modify in (
            lambda casks: (casks / "extra.rb").write_text("arbitrary Ruby"),
            lambda casks: (casks / "flowie@rc.rb").write_text("changed Ruby"),
            lambda casks: (casks / "flowie@rc.rb").unlink(),
            link_cask,
        ):
            with self.subTest(modify=modify):
                result, calls = self.run_fixture("v1.3.1-rc.1", modify=modify)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Homebrew cask", result.stderr)
                self.assertEqual(calls, [])
