#!/usr/bin/env python3
"""Make reproducible Chinese and English Markdown outlines from a public Wikipedia snapshot."""

import argparse
import json
from pathlib import Path
import tempfile

import duckdb


DATASET = 'https://huggingface.co/datasets/wikimedia/wikipedia'
REVISION = 'b04c8d1ceb2f5cd4588862100d08de323dccfbaa'
SHARDS = {'zh': 'train-00000-of-00006.parquet', 'en': 'train-00000-of-00041.parquet'}


def fetch(lang, destination, limit):
    source = f'{DATASET}/resolve/{REVISION}/20231101.{lang}/{SHARDS[lang]}'
    pages = []
    with duckdb.connect() as db, tempfile.TemporaryDirectory(dir=destination) as tmp:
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
        for file in [path, manifest]:
            file.replace(destination / file.name)
        print(f'{lang}: {len(pages)} complete articles in {destination / path.name}', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--mib', type=int, default=100, help='minimum MiB per language (default: 100)')
    parser.add_argument('--out', type=Path, default=Path(__file__).resolve().parents[1] / 'target/bench-data/public-wiki')
    args = parser.parse_args()
    if args.mib <= 0:
        parser.error('--mib must be positive')
    args.out.mkdir(parents=True, exist_ok=True)
    for language in SHARDS:
        fetch(language, args.out, args.mib * 1024**2)
