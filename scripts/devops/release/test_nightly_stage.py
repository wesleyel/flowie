import datetime as dt
import pathlib
import tempfile
import unittest
from nightly_stage import _ASSETS, parse_nightly, staged_manifest, version_for


class NightlyStageTest(unittest.TestCase):
    def test_id_and_non_public_full_manifest(self):
        version = version_for("1.4.0", 10, 2, dt.date(2027, 1, 2))
        self.assertEqual(version, "1.4.0-nightly.20270102.10.2")
        self.assertEqual(parse_nightly(version)[2:], (10, 2))
        with tempfile.TemporaryDirectory() as temp:
            dist = pathlib.Path(temp)
            for suffix in _ASSETS.values():
                (dist / f"Flowie-{version}-{suffix}").write_bytes(suffix.encode())
            result = staged_manifest(version, "a" * 40, dist)
            self.assertFalse(result["published"])
            self.assertEqual(result["channel"], "nightly")
            self.assertEqual(len(result["assets"]), 6)
            self.assertTrue(all(len(v["sha256"]) == 64 and "url" not in v for v in result["assets"].values()))
            self.assertEqual(len((dist / "SHA256SUMS.txt").read_text().splitlines()), 6)
            self.assertFalse((dist / "nightly.json").exists())

    def test_rejects_missing_asset_bad_sha_and_invalid_id(self):
        with tempfile.TemporaryDirectory() as temp:
            version = "1.4.0-nightly.20270102.1.1"
            with self.assertRaises(ValueError):
                staged_manifest(version, "a" * 40, temp)
            with self.assertRaises(ValueError):
                staged_manifest(version, "short", temp)
            self.assertFalse((pathlib.Path(temp) / "nightly-staging.json").exists())
        for bad in ("1.4.0-nightly.20270230.1.1", "1.4.0-nightly.20270101.01.1", "1.4.0-rc.1", "1.4.0"):
            with self.assertRaises(ValueError):
                parse_nightly(bad)


if __name__ == "__main__":
    unittest.main()
