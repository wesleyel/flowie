# Roadmap Wiki

The backlog and design notes live in the [GitHub wiki](https://github.com/wesleyel/flowie/wiki) (in Chinese, kept by the maintainer). Contributors should bring ideas to [Discussions](https://github.com/wesleyel/flowie/discussions) or an issue instead.

## Local setup

```bash
scripts/setup-wiki.sh
```

It clones the wiki into `wiki/`, hides `wiki/` and `.to` from this repository, and installs the [`to`](https://github.com/wesleyel/to) task CLI. Safe to re-run. Commit and push wiki changes inside `wiki/`.

## Layout

Each domain folder (`release/`, `sync/`, `ios/`, `web/`, `desktop/`, `archive/`) holds a `TODO-<scope>.md` board and design pages. `_private/` is local-only. `to` keeps `Home.md` and `_Sidebar.md` up to date.

## `to` commands

Run from the repository root:

- Read: `to scopes`, `to open`, `to ls --scope <scope>`, `to show <ref>`, `to next`
- Change: `to add "title" --scope <scope> --section <sec> --priority <high|medium|low>`, `to edit`, `to mv`, `to done <ref>`, `to uncheck`, `to archive`

## Conventions

- Page names are English Title-Case and must stay unique; never rename a page (its file name is its URL).
- Link pages as `[text](Page-Name)`.
- Cite wiki sections in code and commits as `wiki: Page-Name §n`.
