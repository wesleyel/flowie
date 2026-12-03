# Todo Wiki

The maintainer's todo list lives in the [GitHub wiki](https://github.com/wesleyel/flowie/wiki) (in Chinese). Contributors should bring ideas to [Discussions](https://github.com/wesleyel/flowie/discussions) or an issue instead.

## Local setup

```bash
scripts/setup-wiki.sh
```

It clones the wiki into `wiki/`, hides `wiki/` and `.to` from this repository, and installs the [`to`](https://github.com/wesleyel/to) task CLI. Safe to re-run. Commit and push wiki changes inside `wiki/`.

## Layout

- `TODO.md`: the only board, with three sections: `进行中 · Now`, `待办 · Next`, `以后 · Later`.
- `Home.md`: a short intro; `to` keeps its task list in sync.
- `_private/`: local-only notes, never pushed.

No other pages. A task is one line; add a short note only when the line can't say it.

## `to` commands

Run from the repository root:

- Read: `to open`, `to show <n>`, `to next`
- Change: `to add "title" --section "待办 · Next"`, `to edit <n>`, `to mv <n> --section "进行中 · Now"`, `to done <n>`
- Clean up: `to prune` deletes completed tasks; what shipped belongs in `CHANGELOG.md`.

## Conventions

- Never cite the wiki from code, comments, or commit messages: tasks are deleted when done, so such links rot.
- Design notes go in a code comment or in `docs/`, next to what they describe, not in the wiki.
