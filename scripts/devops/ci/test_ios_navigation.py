"""Offline Simulator selection fixtures; no Xcode or device is needed."""
from pathlib import Path
import importlib.util
import unittest

spec = importlib.util.spec_from_file_location("select_ios_sim", Path(__file__).with_name("select-ios-sim.py"))
selector = importlib.util.module_from_spec(spec)
spec.loader.exec_module(selector)


def device(name, tail, *, available=True, state="Shutdown"):
    return dict(name=name, udid=f"12345678-0000-0000-0000-{tail:012}", isAvailable=available, state=state)


class IosNavigation(unittest.TestCase):
    def test_select_numeric_runtime_and_family(self):
        data = {"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-26-2": [device("iPhone 17", 1)],
            "com.apple.CoreSimulator.SimRuntime.iOS-26-10": [
                device("iPhone 17 Pro", 2, state="Booted"),
                device("iPad Pro", 3),
                device("iPhone 17 Pro Max", 4, available=False),
            ],
            "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [device("iPhone 18", 5)],
        }}
        self.assertEqual(selector.choose(data, "iPhone"), ("iPhone 17 Pro", device("unused", 2)["udid"], True))
        self.assertEqual(selector.choose(data, "iPad"), ("iPad Pro", device("unused", 3)["udid"], False))

    def test_fail_if_no_supported_runtime(self):
        with self.assertRaisesRegex(ValueError, "No available iOS 26"):
            selector.choose({"devices": {}}, "iPhone")
        with self.assertRaisesRegex(ValueError, "unsupported"):
            selector.choose({"devices": {}}, "Mac")
