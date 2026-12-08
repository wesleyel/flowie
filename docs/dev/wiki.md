# Todo Wiki

The maintainer's source task list lives in [todo.txt](../../todo.txt) at the repository root, and its exported GitHub Flavored Markdown view lives in the [GitHub wiki](https://github.com/wesleyel/flowie/wiki) (in Chinese). Contributors should bring ideas to [Discussions](https://github.com/wesleyel/flowie/discussions) or an issue instead.

## Local setup

```bash
FLOWIE_WIKI_URL=<wiki-git-url> FLOWIE_TO_GIT_URL=<to-git-url> scripts/setup-wiki.sh
```

When `FLOWIE_WIKI_URL` is omitted, `scripts/setup-wiki.sh` derives `<origin>.wiki.git` from `git remote get-url origin`. It clones the wiki into `wiki/`, hides `wiki/` from this repository, and installs the `to` task CLI from `FLOWIE_TO_GIT_URL` when missing. Safe to re-run. Commit and push wiki changes inside `wiki/`.

## Layout

- `todo.txt` *(repo root)*: single source of truth (TaskPaper-style indented plain text, never manually grouped).
- `wiki/export.json`: JSON export config passed to `to export -i wiki/export.json`.
- `wiki/TODO.md`: auto-generated GFM view (grouped by `🔥 当前在做` / `⏳ 长期计划` / `✅ 已完成`, sorted by scope). Do not edit manually.
- `wiki/Home.md`: rules (in Chinese) and link to `TODO`.
- `wiki/_private/`: local-only notes, never pushed.

## Format & conventions

- **Prefixes & hierarchy**: `- ` for open tasks, `x ` for completed tasks, 2-space indentation for subtasks, and further 2-space indentation (without `- ` or `x `) for notes.
- **Scopes (`+scope`)**: unrestricted module/domain tag (e.g. `+editor`, `+nav`, `+ui`, `+platform`; never use platform names like `ios` or `mac` as scope); subtasks omit `+scope` and inherit their parent's scope.
- **Tags (`#tag`)**: freeform tags (such as platform tags `#mac`, `#ios`, `#web`, `#linux`, or `#manual`); subtasks inherit parent tags, and tasks with no platform tag apply to `all` platforms when exported.
- **Horizons & dates**: `@now` (short-term active), `@later` (long-term, default when omitted), `@added(YYYY-MM-DD)` (recorded by `to add`), and `@done(YYYY-MM-DD)` (recorded by `to done`, cleared by `to undone`).
- **Notes**: no length limit; start each note with `YYYY-MM-DD` and explain *why* (context, motivation, acceptance criteria, or Discussion/PR/issue links) rather than *what* was implemented. Design detail belongs in code comments or `docs/`.

## Agent workflow

- A new feature idea or bug report the maintainer didn't ask to build: `to add "…" --scope <scope> [--tag <tag>] [--parent <id>] --later -m "YYYY-MM-DD …"` (or batch via JSON `to add -i -`). Group related follow-ups or subtasks under an existing parent task whenever one fits.
- Starting a task: `to edit <id> --now`.
- Finishing one: run `to done <id>` first and stage `todo.txt` in the **same commit** as the code change in the main repository.
- Refreshing and pushing the wiki: run `to export -i wiki/export.json`, commit in `wiki/` as `todo: <what changed>`, and push right away.

## `to` commands

Run from the repository root:

- Read: `to ls --open`, `to ls --open --now`, `to ls --open --scope editor --tag mac`, `to show <id>`, `to --json ls`
- Change: `to add "title" --scope editor --tag mac --now -m "YYYY-MM-DD …"`, `to add "subtask" --parent <id>`, `to add -i -`, `to edit <id> --now`
- Complete / reopen / remove: `to done <id>`, `to undone <id>`, `to rm <id>`
- Export: `to export -i wiki/export.json`

## Conventions

- Never cite the wiki or `todo.txt` task IDs from code, comments, or commit messages.
