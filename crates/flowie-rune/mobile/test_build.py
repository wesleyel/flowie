"""Run with python3 -m unittest discover -s crates/flowie-rune/mobile."""

import importlib.util
import json
import os
from pathlib import Path
import plistlib
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import xml.etree.ElementTree as ET

from android.package import HERE, ICON, check_library

spec = importlib.util.spec_from_file_location("flowie_mobile_build", Path(__file__).with_name("build.py"))
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


class MobileBuildTests(unittest.TestCase):
    def test_android_item_links_reuse_the_activity_and_exclude_files(self):
        a = "{http://schemas.android.com/apk/res/android}"
        activity, = ET.parse(HERE / "AndroidManifest.xml").findall("application/activity")
        self.assertEqual(activity.get(a + "launchMode"), "singleTask")
        view, = (f for f in activity.findall("intent-filter")
                 if f.find("action").get(a + "name") == "android.intent.action.VIEW")
        self.assertEqual({c.get(a + "name") for c in view.findall("category")},
                         {"android.intent.category.DEFAULT", "android.intent.category.BROWSABLE"})
        data, = view.findall("data")
        self.assertEqual(data.attrib, {a + "scheme": "flowie", a + "host": "node", a + "pathPrefix": "/"})

    def test_ios_item_links_preserve_the_rune_scene_and_ipad_configuration(self):
        for target in build.IOS_TARGETS:
            info = build.ios_link_metadata(target, ["--version", "1.2.3", "--build-number", "97",
                                                    "--bundle-id", "org.example.test"])
            self.assertEqual(info["CFBundleURLTypes"][0]["CFBundleURLSchemes"], ["flowie"])
            self.assertEqual(info["CFBundleURLTypes"][0]["CFBundleURLName"], "org.example.test.node")
            self.assertEqual(info["CFBundleVersion"], "97")
            self.assertEqual(info["CFBundleExecutable"], build.BINARY)
            self.assertEqual(info["UIDeviceFamily"], [1, 2])
            self.assertEqual(info["CFBundleIconName"], "AppIcon")
            self.assertEqual("arm64" in info["UIRequiredDeviceCapabilities"], target != "sim-x86_64")
            self.assertIn("UIInterfaceOrientationPortraitUpsideDown", info["UISupportedInterfaceOrientations~ipad"])
            scene = info["UIApplicationSceneManifest"]["UISceneConfigurations"]["UIWindowSceneSessionRoleApplication"][0]
            self.assertEqual(scene["UISceneDelegateClassName"], "RuneIosSceneDelegate")

    def test_apple_links_merge_custom_metadata_once_before_signing(self):
        with tempfile.TemporaryDirectory() as folder:
            original = Path(folder) / "custom.plist"
            raw = plistlib.dumps({"CFBundleIdentifier": "org.example.test", "TestKey": "unchanged",
                                  "CFBundleURLTypes": [{"CFBundleURLSchemes": ["other"]}]})
            original.write_bytes(raw)
            args = ["build.py", "ios", "--target", "device", "--rune-source", folder, "--out", folder,
                    "--item-links", "--", "--info-plist", str(original), "--sign", "test"]
            captured = []

            def inspect(*cmd, **kwargs):
                if cmd[0] != "bash":
                    return
                self.assertIn("--sign", cmd)
                path = Path(cmd[cmd.index("--info-plist") + 1])
                self.assertNotEqual(path, original)
                self.assertEqual(cmd.count("--info-plist"), 1)
                info = plistlib.loads(path.read_bytes())
                self.assertEqual(info, build.ios_link_metadata("device", ["--info-plist", str(path)]))
                captured.append(info)

            with (patch.object(sys, "argv", args), patch.object(sys, "platform", "darwin"),
                  patch.object(build, "run", side_effect=inspect)):
                build.main()
            info, = captured
            self.assertEqual(original.read_bytes(), raw)
            self.assertEqual(info["TestKey"], "unchanged")
            self.assertEqual([row["CFBundleURLSchemes"] for row in info["CFBundleURLTypes"]], [["other"], ["flowie"]])

    def test_linked_bundle_uses_the_workspace_package_version(self):
        metadata = {"packages": [{"name": build.PACKAGE, "version": "2.0.1-preview.3+local"}]}
        with patch("subprocess.check_output", return_value=json.dumps(metadata)):
            info = build.ios_link_metadata("sim", [])
        self.assertEqual(info["CFBundleShortVersionString"], "2.0.1")
        self.assertEqual(info["CFBundleIdentifier"], build.APP_ID)

    def test_android_entry_and_private_providers(self):
        a = "{http://schemas.android.com/apk/res/android}"
        manifest = ET.parse(HERE / "AndroidManifest.xml").getroot()
        self.assertEqual(manifest.get("package"), build.APP_ID)
        app = manifest.find("application")
        self.assertTrue(ICON.is_file())
        self.assertEqual(app.get(a + "extractNativeLibs"), "false")
        activity = app.find("activity")
        self.assertEqual(activity.get(a + "name"), "dev.rune.RuneActivity")
        metadata = {tag.get(a + "name"): tag.get(a + "value") for tag in activity.findall("meta-data")}
        self.assertEqual(metadata["dev.rune.lib_name"], build.PACKAGE.replace("-", "_"))
        for provider in app.findall("provider"):
            self.assertEqual(provider.get(a + "exported"), "false")
        self.assertEqual({p.get(a + "authorities") for p in app.findall("provider")},
                         {build.APP_ID + ".rune." + suffix for suffix in ("share", "clipboard")})

    def test_android_network_security_and_keyboard_dispatch(self):
        a = "{http://schemas.android.com/apk/res/android}"
        app = ET.parse(HERE / "AndroidManifest.xml").find("application")
        self.assertEqual(app.get(a + "name"), build.APP_ID + ".FlowieApplication")
        self.assertEqual(app.get(a + "networkSecurityConfig"), "@xml/network_security_config")
        config = ET.parse(HERE / "res/xml/network_security_config.xml")
        self.assertEqual(config.find("base-config").get("cleartextTrafficPermitted"), "false")
        self.assertEqual([cert.get("src") for cert in config.findall(".//certificates")], ["system"])
        domains = config.findall(".//domain")
        self.assertEqual({domain.text for domain in domains}, {"localhost", "127.0.0.1", "::1"})
        self.assertTrue(all(domain.get("includeSubdomains", "false") == "false" for domain in domains))
        self.assertEqual(app.get(a + "enableOnBackInvokedCallback"), "true")
        self.assertEqual(app.find("activity").get(a + "windowSoftInputMode"), "adjustNothing")

    def test_wrong_abi_or_page_size_blocks_packaging(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            lib = root / "libflowie_rune.so"
            lib.write_bytes(b"\x7fELF\x02\x01".ljust(16, b"\0") + struct.pack("<HH", 3, 183))
            with self.assertRaisesRegex(SystemExit, "x86_64"):
                check_library(root, None, root, lib, "x86_64")
            with patch("subprocess.check_output", return_value="  LOAD   0x0 0x0 RW 0x1000"):
                with self.assertRaisesRegex(SystemExit, "16 KiB"):
                    check_library(root, None, root, lib, "arm64-v8a")

    def test_prebuilt_android_skips_cargo(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            llvm = root / "toolchains/llvm/prebuilt/windows-x86_64/bin"
            llvm.mkdir(parents=True)
            (llvm / ("aarch64-linux-android26-clang" + (".cmd" if os.name == "nt" else ""))).touch()
            env = {v: folder for v in ("ANDROID_HOME", "ANDROID_NDK_HOME", "KOTLIN_HOME", "JAVA_HOME")}
            argv = ["build.py", "android", "--rune-source", folder, "--native-lib", "prebuilt.so"]
            with (patch.dict(os.environ, env), patch.object(sys, "argv", argv),
                  patch("platform.system", return_value="Windows"),
                  patch("subprocess.run") as run, patch("subprocess.check_output") as metadata,
                  patch("android.package.package") as package):
                build.main()
                run.assert_not_called()
                metadata.assert_not_called()
                self.assertEqual(package.call_args.args[6], Path("prebuilt.so"))

    def test_ios_bundle_uses_matching_cargo_binary_and_assets(self):
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "target"
            rune = Path(folder) / "checkout" / "rune"
            manifest = rune / "crates/rune/Cargo.toml"
            metadata = {"packages": [{"name": "rune", "manifest_path": str(manifest)}],
                        "target_directory": str(target)}
            argv = ["build.py", "ios", "--target", "sim", "--", "--install"]
            with (patch.object(sys, "argv", argv), patch.object(sys, "platform", "darwin"),
                  patch("subprocess.check_output", return_value=json.dumps(metadata)),
                  patch.object(build, "run") as run):
                build.main()
                compile_cmd, bundle_cmd = run.call_args_list
                triple = build.IOS_TARGETS["sim"]
                self.assertIn(triple, compile_cmd.args)
                self.assertIn(build.BINARY, compile_cmd.args)
                self.assertIn(target / triple / "debug" / build.BINARY, bundle_cmd.args)
                self.assertIn(rune / "scripts/ios-app", bundle_cmd.args)
                self.assertIn(build.APP_ID, bundle_cmd.args)
                self.assertIn("--install", bundle_cmd.args)
                catalog = bundle_cmd.args[bundle_cmd.args.index("--icon") + 1]
                self.assertTrue((catalog / "AppIcon.appiconset/AppIcon.png").is_file())


if __name__ == "__main__":
    unittest.main()
