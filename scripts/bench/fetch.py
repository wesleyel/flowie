#!/usr/bin/env python3
"""Download or build local benchmark corpora under target/bench-data/ (not kept in git)."""

import argparse
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import urllib.request
import zipfile


ROOT = Path(__file__).resolve().parents[2]
MOBY_DICK_URL = 'https://github.com/jessegrosjean/mobydickworkout/raw/main/moby_dick.opml.zip'
WIKI_DATASET = 'https://huggingface.co/datasets/wikimedia/wikipedia'
WIKI_REVISION = 'b04c8d1ceb2f5cd4588862100d08de323dccfbaa'
WIKI_SHARDS = {'zh': 'train-00000-of-00006.parquet', 'en': 'train-00000-of-00041.parquet'}


def fetch_moby_dick(destination: Path, force: bool = False) -> None:
    override = os.environ.get('FLOWIE_BENCH_OPML')
    if override and not force:
        print(override)
        return
    target = destination / 'moby_dick.opml'
    if target.is_file() and not force:
        print(target)
        return
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination) as tmp:
        tmp_dir = Path(tmp)
        archive = tmp_dir / 'moby_dick.opml.zip'
        with urllib.request.urlopen(MOBY_DICK_URL) as response, archive.open('wb') as out:
            shutil.copyfileobj(response, out)
        with zipfile.ZipFile(archive) as zf:
            members = [name for name in zf.namelist()
                       if name.endswith('.opml') and not name.startswith('__MACOSX/')]
            if not members:
                raise RuntimeError(f'no .opml in {MOBY_DICK_URL}')
            extracted = tmp_dir / 'moby_dick.opml'
            with zf.open(members[0]) as src, extracted.open('wb') as dst:
                shutil.copyfileobj(src, dst)
        extracted.replace(target)
        print(target)


def fetch_wikipedia_lang(duckdb_mod, lang: str, destination: Path, limit: int) -> None:
    source = f'{WIKI_DATASET}/resolve/{WIKI_REVISION}/20231101.{lang}/{WIKI_SHARDS[lang]}'
    pages = []
    with duckdb_mod.connect() as db, tempfile.TemporaryDirectory(dir=destination) as tmp:
        db.execute('SET threads=1')  # Keep the physical article order of this pinned shard.
        cursor = db.execute('SELECT title, text, url FROM read_parquet(?)', [source])
        path = Path(tmp) / f'wiki-{lang}.md'
        with path.open('wb') as output:
            output.write(b'- Wikipedia\n')
            while output.tell() < limit:
                batch = cursor.fetchmany(64)
                if not batch:
                    raise RuntimeError(f'{lang}: shard exhausted before reaching the requested size')
                for title, text, url in batch:
                    output.write(f'  - {title}\n'.encode())
                    for line in text.splitlines():
                        if line.strip():
                            output.write(f'    - {line.strip()}\n'.encode())
                    pages.append(url)
                    if output.tell() >= limit:
                        break
        manifest = path.with_suffix('.sources.json')
        manifest.write_text(json.dumps({'snapshot': source, 'pages': pages}, ensure_ascii=False, indent=2), encoding='utf-8')
        for file in (path, manifest):
            file.replace(destination / file.name)
        print(f'{lang}: {len(pages)} complete articles in {destination / path.name}', flush=True)


def fetch_wikipedia(destination: Path, mib: int, force: bool = False) -> None:
    missing = [lang for lang in WIKI_SHARDS if force or not (destination / f'wiki-{lang}.md').is_file()]
    if not missing:
        for lang in WIKI_SHARDS:
            print(destination / f'wiki-{lang}.md')
        return
    try:
        import duckdb
    except ImportError as exc:
        if shutil.which('uv') and not os.environ.get('FLOWIE_FETCH_NO_UV'):
            env = {**os.environ, 'FLOWIE_FETCH_NO_UV': '1'}
            os.execvpe('uv', ['uv', 'run', '--isolated', '--no-project', '--with', 'duckdb>=1.4,<2', 'python', *sys.argv], env)
        raise SystemExit(
            "duckdb is required; run with:\n"
            "  uv run --isolated --no-project --with 'duckdb>=1.4,<2' python scripts/bench/fetch.py wikipedia"
        ) from exc
    destination.mkdir(parents=True, exist_ok=True)
    for language in missing:
        fetch_wikipedia_lang(duckdb, language, destination, mib * 1024**2)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='corpus', required=True)

    moby = sub.add_parser('moby-dick', help='Download moby_dick.opml for cargo bench -p flowie-core --bench large_outline')
    moby.add_argument('--out', type=Path, default=ROOT / 'target/bench-data',
                      help='output directory (default: target/bench-data)')
    moby.add_argument('--force', action='store_true', help='re-download even when the corpus already exists')

    wiki = sub.add_parser('wikipedia', help='Build reproducible zh/en Markdown outlines from a pinned Wikipedia snapshot')
    wiki.add_argument('--mib', type=int, default=100, help='minimum MiB per language (default: 100)')
    wiki.add_argument('--out', type=Path, default=ROOT / 'target/bench-data/public-wiki',
                      help='output directory (default: target/bench-data/public-wiki)')
    wiki.add_argument('--force', action='store_true', help='rebuild even when the corpora already exist')

    args = parser.parse_args()
    if args.corpus == 'moby-dick':
        fetch_moby_dick(args.out, force=args.force)
    else:
        if args.mib <= 0:
            parser.error('--mib must be positive')
        fetch_wikipedia(args.out, args.mib, force=args.force)


if __name__ == '__main__':
    main()
