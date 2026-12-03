# Todo Wiki

The maintainer's todo list lives in the [GitHub wiki](https://github.com/wesleyel/flowie/wiki) (in Chinese). Contributors should bring ideas to [Discussions](https://github.com/wesleyel/flowie/discussions) or an issue instead.

## Local setup

```bash
scripts/setup-wiki.sh
```

It clones the wiki into `wiki/`, hides `wiki/` and `.to` from this repository, and installs the [`to`](https://github.com/wesleyel/to) task CLI. Safe to re-run. Commit and push wiki changes inside `wiki/`.

## Layout

- `TODO.md`: the only board.
- `Home.md`: the rules (in Chinese) and the open and done counts that `to` keeps in sync; tasks aren't copied there.
- `Archive.md`: completed tasks by date, written by `to archive`.
- `_private/`: local-only notes, never pushed.

No other pages.

## Keeping the list

`TODO.md` has four sections, in this order:

| Section | Holds |
| --- | --- |
| `进行中 · Now` | What is being worked on; at most 3 tasks |
| `待办 · Next` | The next batch, in the order it will be done |
| `以后 · Later` | Wanted, not scheduled |
| `收件箱 · Inbox` | Captured, not yet sorted |

- **Order is priority.** Higher in a section goes first; `to next` takes the top task. Don't use `@high`/`@medium`/`@low`.
- **One line, one outcome.** Start with a verb and say the result (`修复 …`, `支持 …`). Anything bigger than one commit becomes several lines, not subtasks.
- **Notes: two lines at most.** Only why, what counts as done, or a Discussion/issue link. Design detail goes in code comments or `docs/`.
- **Labels: two kinds only.** The area: `#mac` `#ios` `#web` `#linux` `#sync`. Plus `#manual` for what only the maintainer can do (devices, App Store, releases).
- **Tick when done, archive regularly.** `to done <n>`; once a week `to archive` moves completed tasks into `Archive.md`. `CHANGELOG.md` records what shipped.
- **Weekly review.** Archive what is done, sort the Inbox, and refill Now from the top of Next.

## Agent workflow

- A new feature idea or bug report the maintainer didn't ask to build: `to add "…" --section Inbox`, with an area label.
- Starting a task: `to mv <n> --section Now`.
- Finishing one: commit in the main repository, then `to done <n>`.
- Commit each wiki change in `wiki/` as `todo: <what changed>` and push it right away.

## `to` commands

Run from the repository root:

- Read: `to open`, `to next`, `to show <n>`, `to open --label manual`
- Change: `to add "title" --section Next --label ios`, `to edit <n>`, `to mv <n> --section Now`, `to mv <n> <position>`
- Finish: `to done <n>`, `to archive` (weekly)

## Conventions

- Never cite the wiki from code, comments, or commit messages: tasks are renumbered and archived, so such links rot.
