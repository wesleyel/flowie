"""Local packaging tests use synthetic headers. They never launch or sign an application."""

import argparse
import importlib.util
import json
from pathlib import Path
import plistlib
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("flowie_desktop_build", Path(__file__).with_name("build.py"))
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


class DesktopPackageTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.out = Path(scratch.name).resolve() / "Flowie 测试 50%"
        self.bin = self.out.parent / build.BINARY
        self.args = argparse.Namespace(out=self.out, binary=self.bin, target=None, sign=None,
                                       platform="linux", release=False, item_links=False)
        self.elf = b"\x7fELF\x02\x01".ljust(16, b"\0") + struct.pack("<HHIQ", 3, 62, 1, 0x1000)
        self.macho = struct.pack("<IIII", 0xFEEDFACF, 0x0100000C, 0, 2)
        self.bin.write_bytes(self.elf.ljust(64, b"\0"))

    def test_linux_launch_paths_support_spaces_unicode_and_percent(self):
        launcher = build.package(self.args)
        self.assertEqual(launcher.name, build.APP_ID + ".desktop")
        lines = launcher.read_text(encoding="utf-8").splitlines()
        executable = launcher.parent / build.BINARY
        self.assertEqual(executable.read_bytes(), self.bin.read_bytes())
        command = str(executable).replace("\\", "\\\\\\\\").replace("%", "%%")
        self.assertIn(f'Exec="{command}"', lines)
        self.assertIn("StartupWMClass=" + build.APP_ID, lines)
        self.assertEqual((launcher.parent / "icon.png").read_bytes(), (build.ROOT / "assets/icon.png").read_bytes())
        self.assertEqual(build.package(self.args), launcher)

    def test_linux_rejects_an_injected_desktop_field(self):
        with self.assertRaises(ValueError):
            build.desktop_entry(Path("folder\nExec=other"))

    def test_item_links_are_opt_in_and_take_just_one_url(self):
        self.assertNotIn("x-scheme-handler/", build.desktop_entry(self.out))
        entry = build.desktop_entry(self.out, item_links=True)
        self.assertIn("MimeType=x-scheme-handler/flowie;\n", entry)
        command, = (line for line in entry.splitlines() if line.startswith("Exec="))
        self.assertTrue(command.endswith('" %u'))
        self.assertIn("50%%", command)
        self.args.platform = "macos"
        self.args.item_links = True
        self.bin.write_bytes(self.macho.ljust(64, b"\0"))
        with patch("subprocess.run"):
            bundle = build.package(self.args)
        info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
        self.assertEqual(info["CFBundleURLTypes"], [{
            "CFBundleURLName": "org.flowie.rune.node",
            "CFBundleTypeRole": "Viewer",
            "CFBundleURLSchemes": ["flowie"],
        }])

    def test_preserve_unrelated_files(self):
        launcher = build.package(self.args)
        notes = launcher.parent / "notes.md"
        notes.write_text("Keep me", encoding="utf-8")
        with self.assertRaises(ValueError):
            build.package(self.args)
        self.assertEqual(notes.read_text("utf-8"), "Keep me")

    def test_macos_uses_repository_icon_and_workspace_version(self):
        self.args.platform = "macos"
        self.bin.write_bytes(self.macho.ljust(64, b"\0"))
        with patch("subprocess.run") as run:
            bundle = build.package(self.args)
            self.assertNotIn("codesign", [call.args[0][0] for call in run.call_args_list])
        contents = bundle / "Contents"
        info = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleIdentifier"], build.APP_ID)
        self.assertNotIn("CFBundleURLTypes", info)
        self.assertEqual(info["CFBundleShortVersionString"], build.VERSION.split("-")[0].split("+")[0])
        self.assertEqual((contents / "MacOS" / info["CFBundleExecutable"]).read_bytes(), self.bin.read_bytes())
        icon = contents / "Resources" / info["CFBundleIconFile"]
        self.assertEqual(icon.read_bytes(), (build.ROOT / "assets/AppIcon.icns").read_bytes())

    def test_explicit_signature_failure_preserves_previous_bundle(self):
        self.args.platform = "macos"
        self.bin.write_bytes(self.macho.ljust(64, b"\0"))
        with patch("subprocess.run") as run:
            previous = build.package(self.args)
            self.args.sign = "Test Identity"
            self.bin.write_bytes(self.bin.read_bytes() + b"new build")

            def fail_signing(command, **kwargs):
                if command[0] == "codesign":
                    raise subprocess.CalledProcessError(1, command)

            run.side_effect = fail_signing
            with self.assertRaises(subprocess.CalledProcessError):
                build.package(self.args)
            self.assertEqual((previous / "Contents/MacOS" / build.BINARY).stat().st_size, 64)

    def test_reject_wrong_platform_or_architecture_and_android_library(self):
        with self.assertRaises(ValueError):
            build.check_binary(self.bin, "macos", None)
        with self.assertRaises(ValueError):
            build.check_binary(self.bin, "linux", "aarch64-unknown-linux-gnu")
        self.bin.write_bytes(self.elf[:24].ljust(64, b"\0"))
        with self.assertRaises(ValueError):
            build.check_binary(self.bin, "linux", None)

    def test_cargo_selects_matching_binary_with_custom_output(self):
        self.args.release = True
        self.args.target = "x86_64-unknown-linux-gnu"
        records = [{"reason": "compiler-artifact", "target": {"name": "flowie_rune"}, "executable": None},
                   {"reason": "compiler-artifact", "target": {"name": build.BINARY}, "executable": str(self.bin)}]
        with patch("subprocess.check_output", return_value="\n".join(map(json.dumps, records))) as run:
            self.assertEqual(build.cargo_binary(self.args), self.bin)
        for option in ("--release", "--locked", self.args.target, build.BINARY):
            self.assertIn(option, run.call_args.args[0])


if __name__ == "__main__":
    unittest.main()
