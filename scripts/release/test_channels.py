import unittest

from channels import channel, newest_tag, release_key


def published(tag, *, prerelease=False, draft=False):
    return {"tag_name": tag, "draft": draft, "prerelease": prerelease}


class ReleaseChannelsTest(unittest.TestCase):
    def test_highest_semver_not_upload_order(self):
        pages = [[published("v1.9.0"),
                  published("v2.0.0-rc.2", prerelease=True)],
                 [published("v2.0.0-rc.10", prerelease=True),
                  published("v1.10.0")]]
        self.assertEqual(newest_tag(pages, "stable"), "v1.10.0")
        self.assertEqual(newest_tag(pages, "rc"), "v2.0.0-rc.10")
        self.assertEqual(newest_tag(pages, "rc", "v2.0.0"), "v2.0.0")
        self.assertEqual(newest_tag(pages, "stable", "v0.9.0"), "v1.10.0")

    def test_never_leak_pre_or_drafts_into_stable(self):
        pages = [[published("v1.0.0-rc.1", prerelease=True),
                  published("v9.0.0", prerelease=True),
                  published("v9.1.0-rc.1"),
                  published("v9.2.0", draft=True),
                  published("web-preview", prerelease=True),
                  published("v9.3.0-nightly.20270102.1.1", prerelease=True),
                  published("v9.4.0-beta.1", prerelease=True)]]
        self.assertEqual(newest_tag(pages, "stable"), "")
        self.assertEqual(newest_tag(pages, "rc"), "v1.0.0-rc.1")

    def test_stable_patch_does_not_move_rc_back(self):
        pages = [[published("v2.0.0-rc.1", prerelease=True),
                  published("v1.9.9")]]
        self.assertEqual(newest_tag(pages, "stable", "v1.9.10"), "v1.9.10")
        self.assertEqual(newest_tag(pages, "rc", "v1.9.10"), "v2.0.0-rc.1")

    def test_canonical_tags(self):
        self.assertEqual(channel("v1.2.3"), "stable")
        self.assertEqual(channel("v1.2.3-rc.1"), "rc")
        self.assertLess(release_key("v1.2.3-rc.10"), release_key("v1.2.3"))
        for tag in ("v1.2.3-test.1", "v1.2.3-nightly.20270102.1.1", "v1.2.3-beta.1", "v1.02.3", "v1.2.3-rc.01", "v1.2", "web-preview"):
            with self.assertRaises(ValueError):
                channel(tag)


if __name__ == "__main__":
    unittest.main()
