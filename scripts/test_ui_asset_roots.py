"""Test reuse of flowie-ui's generator and generated tables without building GPUI."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


BUILD_RS = Path(__file__).resolve().parents[1] / 'crates/flowie-ui/build.rs'
PROBE = """
include!(concat!(env!("OUT_DIR"), "/locales.rs"));
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

fn main() {
    for (code, text) in LOCALES {
        println!("{code}={text}");
    }
    for (key, bytes) in ICONS {
        println!("{key}={}", std::str::from_utf8(bytes).unwrap());
    }
}
"""


class AssetRoots(unittest.TestCase):
    def test_reused_generator_and_tables(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        a, b, out = root / 'workspace A', root / 'workspace B', root / 'shared out'
        out.mkdir()
        for package, label in [(a, 'A'), (b, 'B')]:
            (package / 'assets/icons').mkdir(parents=True)
            (package / 'locales').mkdir()
            for code in ['aa', 'en', 'zh-CN']:
                (package / f'locales/{code}.json').write_text(f'"{label}-{code}"')
            (package / 'assets/icons/a one.svg').write_text(f'<svg id="{label}"/>')

        suffix = '.exe' if os.name == 'nt' else ''
        generator, probe = root / ('generator' + suffix), root / ('probe' + suffix)
        (root / 'probe.rs').write_text(PROBE)
        rustc = os.environ.get('RUSTC', 'rustc')

        def run(package, *args):
            env = dict(os.environ, CARGO_MANIFEST_DIR=str(package), OUT_DIR=str(out))
            return subprocess.check_output(args, cwd=package, env=env, text=True, timeout=60).splitlines()

        def consume():
            run(b, rustc, '--edition=2021', root / 'probe.rs', '-o', probe)
            return run(b, probe)

        run(a, rustc, '--edition=2021', BUILD_RS, '-o', generator)
        run(a, generator)
        expected = ['en="B-en"', 'aa="B-aa"', 'zh-CN="B-zh-CN"', 'icons/a one.svg=<svg id="B"/>']
        with self.subTest(reused='tables'):
            # Even if the generator does not run again, compilation in B must read B's contents.
            self.assertEqual(consume(), expected)

        with self.subTest(reused='generator'):
            # Same generator binary, but the inputs now include files found only in B.
            icon = 'z "two".svg' if os.name != 'nt' else 'z two.svg'
            (b / 'assets/icons' / icon).write_text('<svg/>')
            (b / 'locales/fr.json').write_text('"B-fr"')
            watches = run(b, generator)
            self.assertEqual(consume(), expected[:2] + ['fr="B-fr"'] + expected[2:] + [f'icons/{icon}=<svg/>'])
            self.assertCountEqual(watches, ['cargo:rerun-if-changed=assets/icons', 'cargo:rerun-if-changed=locales'])


if __name__ == '__main__':
    unittest.main()
