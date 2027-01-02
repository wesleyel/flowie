import hashlib
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import docker_ci as ci

IMAGE = "ghcr.io/wesleyel/flowie-server"


class DockerCiTests(unittest.TestCase):
    def test_image_and_toolchain_outputs(self):
        with patch.dict(os.environ, {"REGISTRY": "ghcr.io", "GITHUB_REPOSITORY": "Wesleyel/Flowie"}):
            self.assertEqual(ci.image_name(), IMAGE)
        with tempfile.TemporaryDirectory() as temp:
            p = Path(temp) / "rust-toolchain.toml"
            p.write_text('[toolchain]\nchannel = "1.99.0"\n')
            self.assertEqual(ci.rust_version(p), "1.99.0")
            p.write_text('[toolchain]\nprofile = "minimal"\n')
            with self.assertRaises(ValueError):
                ci.rust_version(p)

    def test_stable_latest_ignores_rc_and_nightly(self):
        releases = [[
            {"tag_name": "v1.4.10", "draft": False, "prerelease": False},
            {"tag_name": "v2.0.0-rc.10", "draft": False, "prerelease": True},
            {"tag_name": "v9.0.0", "draft": True, "prerelease": False},
        ]]
        refs = [[{"ref": "refs/tags/v2.0.0-rc.2"}, {"ref": "refs/tags/v3.0.0-nightly.20270101.1"}]]
        self.assertTrue(ci.highest_stable("v1.4.10", releases, refs))
        self.assertFalse(ci.highest_stable("v1.4.2", releases, refs))
        self.assertFalse(ci.highest_stable("v2.0.0-rc.2", releases, refs))
        refs.append([{"ref": "refs/tags/v1.4.11"}])
        self.assertFalse(ci.highest_stable("v1.4.10", releases, refs))
        with self.assertRaises(ValueError):
            ci.highest_stable("v3.0.0-nightly.20270101.1", releases, refs)

    @patch("docker_ci.subprocess.check_output")
    def test_latest_queries_both_api_endpoints(self, gh):
        gh.side_effect = [b"[[]]", b'[[{"ref":"refs/tags/v1.3.1"}]]']
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {
            "GITHUB_OUTPUT": str(Path(temp) / "output"),
            "GITHUB_REPOSITORY": "wesleyel/flowie",
            "GITHUB_REF_NAME": "v1.3.0",
        }):
            ci.check_latest()
            self.assertEqual(Path(os.environ["GITHUB_OUTPUT"]).read_text(), "is_latest=false\n")
        self.assertEqual(gh.call_count, 2)
        self.assertIn("repos/wesleyel/flowie/releases", gh.call_args_list[0].args[0])
        self.assertIn("repos/wesleyel/flowie/git/matching-refs/tags/v", gh.call_args_list[1].args[0])

    def test_digest_files_are_validated(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for bad in ("", "sha256:../../file", "sha256:" + "a" * 63):
                with self.assertRaises(ValueError):
                    ci.export_digest(directory, bad)
            ci.export_digest(directory, "sha256:" + "f" * 64)
            self.assertTrue((directory / ("f" * 64)).is_file())

    @patch("docker_ci.subprocess.check_output")
    @patch("docker_ci.subprocess.run")
    def test_manifest_create_and_raw_digest(self, run, inspect):
        raw = b'{"manifests":[{"digest":"x"}]}\n'
        inspect.return_value = raw
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            digests = ["a" * 64, "b" * 64]
            for digest in digests:
                ci.export_digest(directory, "sha256:" + digest)
            tags = [f"{IMAGE}:1.3.0", f"{IMAGE}:latest"]
            result = ci.publish_manifest(directory, IMAGE, "\n".join(tags))
            run.assert_called_once_with([
                "docker", "buildx", "imagetools", "create",
                "-t", tags[0], "-t", tags[1],
                *(f"{IMAGE}@sha256:{digest}" for digest in digests),
            ], check=True)
            inspect.assert_called_once_with(["docker", "buildx", "imagetools", "inspect", tags[0], "--raw"])
            self.assertEqual(result, "sha256:" + hashlib.sha256(raw).hexdigest())

    @patch("docker_ci.subprocess.run")
    def test_bad_manifest_fails_before_docker(self, run):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            ci.export_digest(directory, "sha256:" + "a" * 64)
            with self.assertRaises(ValueError):
                ci.publish_manifest(directory, IMAGE, f"{IMAGE}:latest")
            ci.export_digest(directory, "sha256:" + "b" * 64)
            for bad in ("", "-t", f"{IMAGE}:latest;evil", "other/image:1"):
                with self.assertRaises(ValueError):
                    ci.publish_manifest(directory, IMAGE, bad)
        run.assert_not_called()
