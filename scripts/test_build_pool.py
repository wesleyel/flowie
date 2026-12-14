"""Process-level tests for scripts/build-pool, isolated from real build leases."""
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time
import unittest

POOL = str(Path(__file__).with_name("build-pool").resolve())
HOLD = """
import os, sys
n = os.environ['FLOWIE_BUILD_TOKENS']
assert all(os.environ[k] == n for k in ('CARGO_BUILD_JOBS', 'RUST_TEST_THREADS', 'RAYON_NUM_THREADS'))
print(n, flush=True)
sys.stdin.read()
"""


class PoolTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = {k: v for k, v in os.environ.items()
                    if k not in ('FLOWIE_BUILD_TOKENS', 'CARGO_TARGET_DIR') and not k.startswith('GIT_')}
        subprocess.run(['git', 'init', '-q'], cwd=self.root, env=self.env, check=True)

    def call(self, *args):
        return subprocess.run([POOL, *args], cwd=self.root, env=self.env,
                              capture_output=True, text=True, timeout=5)

    def hold(self, target, expected):
        p = subprocess.Popen([POOL, '--target-dir', target, '--', sys.executable, '-c', HOLD],
                             cwd=self.root, env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(p.communicate)
        self.addCleanup(p.kill)
        self.assertTrue(select.select([p.stdout], [], [], 5)[0])
        self.assertEqual(int(p.stdout.readline()), expected)
        return p

    def test_capacity_and_crash_recovery(self):
        first = self.hold('native', 6)
        self.hold('web', 4)
        self.assertIn('10/10', self.call('--status').stdout)
        self.assertEqual(self.call('--timeout', '0', '--cpu-only', '--', 'true').returncode, 75)
        first.kill()
        first.wait(timeout=3)
        self.hold('native', 6)

    def test_busy_cache_waiter_does_not_block_another_cache(self):
        first = self.hold('native', 6)
        waiter = subprocess.Popen([POOL, '--target-dir', 'native', '--timeout', '5', '--', 'true'],
                                  cwd=self.root, env=self.env)
        self.addCleanup(waiter.wait)
        self.addCleanup(waiter.kill)
        deadline = time.monotonic() + 3
        while 'waiting' not in self.call('--status').stdout:
            self.assertLess(time.monotonic(), deadline)
        self.hold('web', 4)
        self.assertIsNone(waiter.poll())
        first.communicate(timeout=3)
        self.assertEqual(waiter.wait(timeout=4), 0)

    def test_cache_alias_and_minimum(self):
        self.hold('target', 6)
        (self.root / 'alias').symlink_to('target')
        self.assertEqual(self.call('--timeout', '0', '--target-dir', 'alias', '--', 'true').returncode, 75)
        self.assertEqual(self.call('--timeout', '0', '--min', '5', '--cpu-only', '--', 'true').returncode, 75)
        self.hold('other', 4)

    def test_cache_reuse_and_failure(self):
        self.env['CARGO_TARGET_DIR'] = 'warm'
        code = 'import os,pathlib; p=pathlib.Path(os.environ["CARGO_TARGET_DIR"]); p.mkdir(); (p/"marker").touch(); exit(17)'
        self.assertEqual(self.call('--', sys.executable, '-c', code).returncode, 17)
        self.assertEqual(self.call('--', 'sh', '-c', 'test -f "$CARGO_TARGET_DIR/marker"').returncode, 0)
        self.assertIn('0/10', self.call('--status').stdout)
        self.assertEqual(self.call('-j11', '--', 'true').returncode, 2)
        self.assertEqual(self.call('--', 'cargo', 'build', '-j8').returncode, 2)


if __name__ == '__main__':
    unittest.main()
