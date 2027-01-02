"""Offline, unprivileged tests. Fixtures are never executed or published."""
import io
import json
import os
import stat
import struct
import subprocess
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

import distribution as d
import prepare


def pe():
    data = bytearray(256)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3c, 0x80)
    data[0x80:0x86] = b"PE\0\0\x64\x86"
    return bytes(data)


def elf(appimage=False):
    data = bytearray(64)
    data[:6] = b"\x7fELF\x02\x01"
    data[18:20] = b"\x3e\0"
    if appimage:
        data[8:11] = b"AI\x02"
    return bytes(data)


def make_zip(path, extra=None, text=pe()):
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("Flowie/Flowie.exe", text)
        archive.writestr("Flowie/LICENSE", b"license")
        if extra is not None:
            archive.writestr(extra, b"no")


def make_tar(path, version, extra=None, symlink=False):
    root = f"Flowie-{version}-linux-x86_64"
    files = {
        "bin/flowie": elf(),
        f"share/applications/{d.APP_ID}.desktop": b"desktop",
        f"share/mime/packages/{d.APP_ID}.xml": b"mime",
        f"share/icons/hicolor/256x256/apps/{d.APP_ID}.png": b"icon",
        "share/doc/flowie/LICENSE": b"license",
    }
    with tarfile.open(path, "w:gz") as archive:
        for name, data in files.items():
            entry = tarfile.TarInfo(f"{root}/{name}")
            entry.mode = 0o755 if name == "bin/flowie" else 0o644
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))
        if extra:
            entry = tarfile.TarInfo(extra)
            if symlink:
                entry.type = tarfile.SYMTYPE
                entry.linkname = "/tmp"
                archive.addfile(entry)
            else:
                entry.size = 2
                archive.addfile(entry, io.BytesIO(b"no"))


class DistributionCheck(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.tag = "v1.3.0"
        self.files = d.filenames(self.tag)
        self.sums = {name: "a" * 64 for name in self.files}

    def write_manifest(self, values):
        return "\n".join(f"{value}  {key}" for key, value in values.items()) + "\n"

    def fixture_release(self, tag=None):
        tag = tag or self.tag
        names = d.filenames(tag) + [d.SUMS]
        return {"tag_name": tag, "draft": False, "immutable": True, "prerelease": "-rc." in tag,
                "assets": [{"name": name, "size": 12, "state": "uploaded",
                            "digest": "sha256:" + "a" * 64} for name in names]}

    def test_channels(self):
        for tag in ("v1.3.0", "v1.3.1", "v1.4.0-rc.2"):
            self.assertEqual(d.version_of(tag), tag[1:])
        for tag in ("v1.4.0-beta.1", "v1.4.0-nightly.20270102.2.1", "nightly",
                    "v1.4.0-rc.0", "v1.4.0-rc.01", "v01.2.3", "v1.2.3\n",
                    "../v1.2.3", "--output=/tmp/bad", "v1.2.3+metadata"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                d.version_of(tag)

    def test_checksum_all_six_exact(self):
        good = self.write_manifest(self.sums)
        self.assertEqual(d.parse_sums(self.tag, good), self.sums)
        for bad in (
            good + good.splitlines()[0] + "\n",  # duplicate
            good.replace(self.files[0], "../" + self.files[0]),
            good.replace(self.files[0], "wrong.dmg"),
            good.replace("a" * 64, "z" * 64, 1),
            good + "evil.txt",
            "\n".join(good.splitlines()[1:]),
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                d.parse_sums(self.tag, bad)

    def test_published_channel_and_asset_metadata(self):
        self.assertEqual(set(d.release_metadata(self.tag, self.fixture_release())), set(self.files) | {d.SUMS})
        for key, value in (("draft", True), ("immutable", False), ("prerelease", True), ("tag_name", "v1.4.0")):
            row = self.fixture_release()
            row[key] = value
            with self.assertRaises(ValueError):
                d.release_metadata(self.tag, row)
        for field, value in (("state", "new"), ("size", 0), ("digest", None),
                             ("name", "other")):
            row = self.fixture_release()
            row["assets"][0][field] = value
            with self.assertRaises(ValueError):
                d.release_metadata(self.tag, row)
        row = self.fixture_release()
        row["assets"].append(row["assets"][0])
        with self.assertRaises(ValueError):
            d.release_metadata(self.tag, row)

    def test_release_download_attests_every_exact_asset(self):
        path = self.directory / "downloads"
        payloads = {name: name.encode() for name in self.files}
        sums = {name: d.hashlib.sha256(data).hexdigest() for name, data in payloads.items()}
        payloads[d.SUMS] = self.write_manifest(sums).encode()
        release = self.fixture_release()
        for asset in release["assets"]:
            data = payloads[asset["name"]]
            asset.update(size=len(data), digest="sha256:" + d.hashlib.sha256(data).hexdigest())
        calls = []

        def fake_run(args, check):
            self.assertTrue(check)
            calls.append(args)
            if args[:3] == ["gh", "release", "download"]:
                for name, data in payloads.items():
                    (path / name).write_bytes(data)

        with patch.object(d, "invoke", return_value=json.dumps(release)), patch.object(d.subprocess, "run", side_effect=fake_run):
            self.assertEqual(d.download_release(self.tag, path), sums)
        attestations = [args for args in calls if args[:3] == ["gh", "attestation", "verify"]]
        self.assertEqual(len(attestations), 7)
        for args in attestations:
            self.assertIn(f"refs/tags/{self.tag}", args)
            self.assertIn(f"{d.REPO}/.github/workflows/release.yml", args)
            self.assertIn("--deny-self-hosted-runners", args)

    def test_checksum_tamper(self):
        for name in self.files:
            (self.directory / name).write_text(name)
        sums = {name: d.sha256(self.directory / name) for name in self.files}
        d.check_bytes(self.tag, self.directory, sums)
        (self.directory / self.files[0]).write_text("tampered")
        with self.assertRaises(ValueError):
            d.check_bytes(self.tag, self.directory, sums)

    def test_zip_path_and_binary_validation(self):
        path = self.directory / "win.zip"
        make_zip(path)
        d.check_zip(path)
        for extra in ("Flowie/../evil", "Flowie/flowie.EXE", "Flowie/C:evil", "Flowie\\evil", "/abs"):
            with self.subTest(extra=extra):
                make_zip(path, extra)
                with self.assertRaises(ValueError):
                    d.check_zip(path)
        make_zip(path, text=b"MZ")
        with self.assertRaises(ValueError):
            d.check_zip(path)

    def test_tar_path_and_binary_validation(self):
        path = self.directory / "linux.tar.gz"
        make_tar(path, self.tag[1:])
        d.check_tar(path, self.tag[1:])
        root = f"Flowie-{self.tag[1:]}-linux-x86_64"
        for extra, symbolic in ((f"{root}/../escape", False),
                                (f"{root}/share/not-a-file", True),
                                (f"{root}/share/not-a-file", False)):
            make_tar(path, self.tag[1:], extra, symbolic)
            with self.assertRaises(ValueError):
                d.check_tar(path, self.tag[1:])

    def test_format_headers(self):
        (self.directory / self.files[0]).write_bytes(b"koly" + bytes(508))
        (self.directory / self.files[1]).write_bytes(b"koly" + bytes(508))
        (self.directory / self.files[2]).write_bytes(pe())
        make_zip(self.directory / self.files[3])
        make_tar(self.directory / self.files[4], self.tag[1:])
        (self.directory / self.files[5]).write_bytes(elf(appimage=True))
        d.check_formats(self.tag, self.directory)
        (self.directory / self.files[5]).write_bytes(elf())
        with self.assertRaises(ValueError):
            d.check_formats(self.tag, self.directory)

    def test_render_stable_and_rc_isolation(self):
        out = self.directory / "stable"
        d.render(self.tag, self.sums, out)
        stable = (out / "homebrew/Casks/flowie.rb").read_text()
        rc = (out / "homebrew/Casks/flowie@rc.rb").read_text()
        self.assertIn('conflicts_with cask: "flowie@rc"', stable)
        self.assertIn('conflicts_with cask: "flowie"', rc)
        self.assertIn('url "https://flowie.org/updates/rc.json"', rc)
        self.assertNotIn("auto_updates", stable)
        installer, = out.glob("winget/**/Flowie.Flowie.installer.yaml")
        self.assertIn("-windows-x64-setup.exe", installer.read_text())
        self.assertIn(d.PRODUCT_CODE, installer.read_text())
        self.assertNotIn("-windows-x64.zip", installer.read_text())
        scoop = json.loads((out / "staged/scoop/flowie.json").read_text())
        self.assertIn("flowie.package-managed", scoop["post_install"])
        self.assertTrue(scoop["architecture"]["64bit"]["url"].endswith("-windows-x64.zip"))
        pkgbuild = out / "staged/aur/PKGBUILD"
        subprocess.run(["bash", "-n", str(pkgbuild)], check=True)
        src = self.directory / "src"
        actual_tar = self.directory / "release.tar.gz"
        make_tar(actual_tar, self.tag[1:])
        # Fixture paths were generated, validated and contain no symlinks.
        src.mkdir()
        with tarfile.open(actual_tar) as archive:
            if hasattr(tarfile, "data_filter"):
                archive.extractall(src, filter="data")
            else:
                archive.extractall(src)
        package = self.directory / "pkg"
        subprocess.run(["bash", "-c", 'set -e; source "$1"; srcdir="$2"; pkgdir="$3"; package',
                        "_", str(pkgbuild), str(src), str(package)], check=True)
        self.assertTrue((package / "usr/bin/flowie.package-managed").is_file())
        self.assertTrue((package / "usr/bin/flowie").stat().st_mode & stat.S_IXUSR)
        self.assertTrue((package / f"usr/share/applications/{d.APP_ID}.desktop").is_file())
        tag = "v1.4.0-rc.1"
        rc_out = self.directory / "rc"
        d.render(tag, {f: "b"*64 for f in d.filenames(tag)}, rc_out)
        self.assertFalse((rc_out / "homebrew/Casks/flowie.rb").exists())
        self.assertFalse((rc_out / "winget").exists())
        self.assertFalse((rc_out / "staged").exists())
        self.assertIn('version "1.4.0-rc.1"', (rc_out / "homebrew/Casks/flowie@rc.rb").read_text())

    def test_native_context_matches_verified_report(self):
        out = self.directory / "release"
        d.render(self.tag, self.sums, out)
        report = out / "report.json"
        d.verify_context(report, self.tag[1:], "stable")
        for version, channel in (("1.4.0", "stable"), (self.tag[1:], "rc"),
                                 ("1.3.0\nmalicious=true", "stable")):
            with self.subTest(version=version, channel=channel), self.assertRaises(ValueError):
                d.verify_context(report, version, channel)
        row = json.loads(report.read_text())
        row["assets"].pop(self.files[0])
        report.write_text(json.dumps(row))
        with self.assertRaises(ValueError):
            d.verify_context(report, self.tag[1:], "stable")

    def test_prepare_ci_outputs_are_validated(self):
        tag = "v1.4.0-rc.1"
        sums = {name: "a" * 64 for name in d.filenames(tag)}
        output = self.directory / "github-output"
        summary = self.directory / "github-summary"
        out = self.directory / "distribution"
        env = {"TAG": tag, "RUNNER_TEMP": str(self.directory),
               "GITHUB_OUTPUT": str(output), "GITHUB_STEP_SUMMARY": str(summary)}

        def prepare_fixture(requested_tag, downloads, target):
            self.assertEqual(requested_tag, tag)
            self.assertEqual(downloads, self.directory / "flowie-downloads")
            self.assertEqual(target, out)
            d.render(tag, sums, target)

        with patch.dict(os.environ, env), patch.object(prepare, "prepare_release", side_effect=prepare_fixture):
            prepare.main()
        self.assertEqual(output.read_text(), "version=1.4.0-rc.1\nchannel=rc\n")
        self.assertIn("SHA256SUMS.txt verified", summary.read_text())
        report = out / "report.json"
        row = json.loads(report.read_text())
        row["tag"] += "\nmalicious=true"
        report.write_text(json.dumps(row))
        with self.assertRaises(ValueError):
            prepare.write_outputs(report, output, summary)
        self.assertEqual(output.read_text(), "version=1.4.0-rc.1\nchannel=rc\n")

    def test_native_verification(self):
        asset = self.directory / self.files[0]
        asset.write_bytes(b"download")
        report = self.directory / "report.json"
        report.write_text(json.dumps({"tag": self.tag, "assets": {asset.name: d.sha256(asset)}}))
        d.verify_native_file(report, asset)
        asset.write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            d.verify_native_file(report, asset)


if __name__ == "__main__":
    unittest.main()
