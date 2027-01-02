"""Offline web release checks; the fixture replaces gh and curl."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

WEB = Path(__file__).resolve().parent
SYNC = WEB.parent / "shared" / "sync-site.sh"


class TestWebPipeline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.log = self.root / "calls"
        mock = '''#!/usr/bin/env python3
import os, sys, json, pathlib
tool = pathlib.Path(sys.argv[0]).name
with open(os.environ["CALL_LOG"], "a") as f:
    f.write(json.dumps([tool, *sys.argv[1:]]) + "\\n")
if tool == "gh" and sys.argv[1:3] == ["release", "view"]:
    sys.exit(int(os.environ.get("VIEW_STATUS", "0")))
if tool == "curl":
    sys.exit(int(os.environ.get("CURL_STATUS", "0")))
'''
        for tool in ("gh", "curl"):
            path = self.root / tool
            path.write_text(mock)
            path.chmod(0o755)
        self.env = {"PATH": str(self.root) + os.pathsep + os.environ["PATH"],
                    "CALL_LOG": str(self.log), "RUNNER_TEMP": str(self.root),
                    "GITHUB_REPOSITORY": "wesleyel/flowie"}

    def execute(self, script, **env):
        return subprocess.run(["bash", str(script)], cwd=self.root,
                              env={**self.env, **env}, capture_output=True, text=True)

    def calls(self):
        return [json.loads(x) for x in self.log.read_text().splitlines()] if self.log.exists() else []

    def test_redirects(self):
        self.assertEqual(self.execute(WEB / "generate-redirects.sh").returncode, 0)
        for file, path in {"index.html": "", "404.html": "", "download.html": "download/",
                           "privacy.html": "privacy/", "terms.html": "terms/",
                           "alternatives.html": "alternatives/", "app/index.html": "app/"}.items():
            text = (self.root / "_redirect" / file).read_text()
            target = f"https://flowie.org/{path}"
            self.assertIn(f'<link rel="canonical" href="{target}">', text)
            self.assertIn(f'location.replace("{target}" + location.search + location.hash)', text)

    def test_create_rolling_preview(self):
        self.assertEqual(self.execute(WEB / "publish-preview.sh", VIEW_STATUS="1").returncode, 0)
        _, create = self.calls()
        self.assertEqual(create[:5], ["gh", "release", "create", "web-preview",
                                     str(self.root / "flowie-web-dist.tar.gz")])
        self.assertIn("--prerelease", create)
        self.assertIn("--latest=false", create)

    def test_upload_existing_preview(self):
        self.assertEqual(self.execute(WEB / "publish-preview.sh").returncode, 0)
        _, upload = self.calls()
        self.assertEqual(upload[:4], ["gh", "release", "upload", "web-preview"])
        self.assertIn("--clobber", upload)

    def test_sync_no_secrets(self):
        self.assertEqual(self.execute(SYNC).returncode, 0)
        self.assertEqual(self.calls(), [])

    def test_sync_services(self):
        res = self.execute(SYNC, DEPLOY_HOOK="https://example.invalid/hook",
                           DISPATCH_TOKEN="fixture-token", FLOWIE_SITE_REPO="wesleyel/flowie-site")
        self.assertEqual(res.returncode, 0)
        curl, dispatch = self.calls()
        self.assertEqual(curl, ["curl", "-fsSL", "-X", "POST", "https://example.invalid/hook"])
        self.assertEqual(dispatch, ["gh", "api", "repos/wesleyel/flowie-site/dispatches",
                                    "-f", "event_type=upstream-updated"])
        self.assertNotIn("fixture-token", res.stdout + res.stderr)

    def test_hook_failure(self):
        res = self.execute(SYNC, DEPLOY_HOOK="https://example.invalid/secret-hook",
                           DISPATCH_TOKEN="fixture-token", FLOWIE_SITE_REPO="wesleyel/flowie-site",
                           CURL_STATUS="1")
        self.assertNotEqual(res.returncode, 0)
        self.assertEqual(len(self.calls()), 1)
        self.assertNotIn("secret-hook", res.stdout + res.stderr)

    def test_invalid_repository(self):
        self.assertNotEqual(self.execute(SYNC, DISPATCH_TOKEN="fixture-token",
                                         FLOWIE_SITE_REPO="bad?repo").returncode, 0)
        self.assertEqual(self.calls(), [])


if __name__ == "__main__":
    unittest.main()
