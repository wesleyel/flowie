#!/usr/bin/env python3
"""Run the same desktop outline workload on Chinese and English Wikipedia Markdown."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]


def run(*args, **kwargs):
    return subprocess.run(args, check=True, text=True, **kwargs)


def build_bench():
    build = run('cargo', 'build', '--release', '--locked', '--no-default-features', '-p', 'flowie-app',
                '--bench', 'super_outline', '--message-format=json-render-diagnostics',
                cwd=ROOT, stdout=subprocess.PIPE)
    for line in build.stdout.splitlines():
        artifact = json.loads(line)
        if (artifact.get('reason') == 'compiler-artifact' and
                artifact['target']['name'] == 'super_outline' and artifact.get('executable')):
            return artifact['executable']
    raise RuntimeError('Cargo did not report a super_outline executable')


def describe(path):
    digest = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            digest.update(chunk)
    return {'path': str(path), 'bytes': path.stat().st_size, 'sha256': digest.hexdigest()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('zh', type=Path, help='Chinese UTF-8 Markdown file')
    parser.add_argument('en', type=Path, help='English UTF-8 Markdown file')
    parser.add_argument('--runs', type=int, default=20)
    parser.add_argument('--warmup', type=int, default=2)
    parser.add_argument('--out', type=Path, default=ROOT / 'target/bench-data/results')
    args = parser.parse_args()
    if args.runs < 2 or args.warmup < 0:
        parser.error('use at least two runs and a nonnegative warmup count')
    if not shutil.which('hyperfine'):
        parser.error('install hyperfine first')
    inputs = {'zh': args.zh.resolve(), 'en': args.en.resolve()}
    for path in inputs.values():
        if not path.is_file():
            parser.error(f'missing corpus: {path}')
    if inputs['zh'].samefile(inputs['en']):
        parser.error('supply separate Chinese and English files')

    exe = build_bench()
    args.out.mkdir(parents=True, exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix='wikipedia-', dir=args.out)).resolve()
    metadata = {'git': run('git', 'rev-parse', 'HEAD', cwd=ROOT, capture_output=True).stdout.strip(),
                'git_status': run('git', 'status', '--porcelain', cwd=ROOT, capture_output=True).stdout.splitlines(),
                'rustc': run('rustc', '-V', capture_output=True).stdout.strip(),
                'platform': platform.platform(), 'machine': platform.machine(),
                'hyperfine': run('hyperfine', '--version', capture_output=True).stdout.strip(),
                'runs': args.runs, 'warmup': args.warmup, 'inputs': {}}
    print(f'Report directory: {report}', flush=True)
    with tempfile.TemporaryDirectory(prefix='flowie-wiki-') as tmp:
        work = Path(tmp)
        # Fixed relative command names keep shell quoting and arbitrary input paths out of timings.
        bench = 'bench' + Path(exe).suffix
        shutil.copy2(exe, work / bench)
        commands = []
        for lang, path in inputs.items():
            prepared = run(work / bench, 'wikipedia', 'prepare', path, f'{lang}.sqlite', cwd=work, stdout=subprocess.PIPE)
            metadata['inputs'][lang] = {**describe(path), **json.loads(prepared.stdout)}
            commands.extend(['--command-name', lang, f'./{bench} wikipedia run {lang}.sqlite {lang}.jsonl'])
        (report / 'inputs.json').write_text(json.dumps(metadata, ensure_ascii=False, indent=2) + '\n')
        run('hyperfine', '--shell=none', '--warmup', str(args.warmup), '--runs', str(args.runs),
            '--export-json', report / 'wall-clock.json', *commands, cwd=work)
        print('\nFirst-draw timings (ms)\n\nlanguage  operation   median      p95')
        for lang in inputs:
            samples = [json.loads(line) for line in (work / f'{lang}.jsonl').read_text().splitlines()]
            if len(samples) != args.runs + args.warmup:
                raise RuntimeError(f'{lang}: unexpected number of samples: {len(samples)}')
            measured = samples[args.warmup:]
            (report / f'{lang}-phases.json').write_text(json.dumps(measured, indent=2) + '\n')
            for metric in ['open_ms', 'collapse_ms', 'expand_ms']:
                times = sorted(row[metric] for row in measured)
                p95 = times[math.ceil(.95 * len(times)) - 1]
                print(f'{lang:8s}  {metric:11s} {statistics.median(times):7.2f}  {p95:7.2f}')


if __name__ == '__main__':
    main()
