# Using Flowie

The first launch opens a tutorial outline (Getting started, Examples and a full Manual); **Help → Flowie Tutorial** adds a fresh copy. **Settings** (`⌘,`) holds appearance, editor options, language and shortcuts: click a shortcut to change it, or `+` to add a key or mouse button.

In the [browser version](sync.md#in-a-browser-preview), shortcuts that the browser reserves use alternatives (for example `⌃⌘←` / `⌃⌘→` for back and forward); the in-window menu bar shows them all.

## Keyboard shortcuts

Shortcuts are shown for macOS. On Windows and Linux, ⌘ is Ctrl, `⌘⌥` fold levels and back/forward use `Alt+1–3` / `Alt+0` and `Alt+←` / `Alt+→`, external link uses `Alt+K`, and reading / typewriter modes use `Alt+Shift+R` / `Alt+Shift+T`. Less frequent commands (colors, block types, import/export, mirror, star, calendar, Trash) stay unbound by default so you can run them from `/` or the Command Palette (`⌘⇧K`), or assign keys in **Settings → Shortcuts**.

| Key | Action |
|---|---|
| Enter / Shift-Enter | New bullet (splits at caret) / line break inside bullet or note |
| ⌥Enter / ⌘Enter | Edit or leave note / complete (or check a to-do) |
| Tab / Shift-Tab | Indent / outdent |
| Backspace at start | Merge into the bullet above |
| ⌘K / ⌘⇧K | Quick jump to any page (type `>` for commands) / Command Palette |
| ⌘] / ⌘[ | Zoom into bullet / zoom out to parent |
| Mouse back / forward, ⌘⌥← / ⌘⌥→ | Previous / next visited page (restores search and scroll position) |
| ⌘⇧T / ⌘⇧H | Today's journal page / Home |
| ⌘\ | Show / hide outline sidebar |
| ⌘↑ / ⌘↓ | Collapse / expand bullet |
| ⌘⇧↑ / ⌘⇧↓ | Move bullet up / down |
| ⌘⌥1 … ⌘⌥3 / ⌘⌥0 | Show 1–3 levels / expand all |
| ⌘D / ⌘⇧Backspace | Duplicate bullet subtree / delete bullet (kept in Trash for 30 days) |
| ⌘⇧M | Move to… (an existing bullet or a new page on Home) |
| ⌘⌥R / ⌘⌥T | Reading mode / typewriter mode |
| ⌘B / ⌘I | Bold / italic |
| ⌘E / ⌘⇧E / ⌘⌥K | Inline code / inline math (`$…$`) / external link |
| ⌘C / ⌘⇧C | Copy / copy as plain text (without markup or list prefixes) |
| ⌘Z / ⌘⇧Z | Undo / redo |
| ⌘F, ⌘G / ⌘⇧G | Search, next / previous match |
| Esc | Select whole bullets; Shift-↑/↓ or dragging across rows extends |
| Home / End (macOS also ⌘← / ⌘→, ⌃A / ⌃E) | Jump to line start / end (Shift extends selection) |
| PgUp / PgDn, ⌘⌥↑ / ⌘⌥↓ | Scroll by page, or jump to top / bottom of page |
| `/` (or `、` from a Chinese input method) | Slash menu: block types, templates, colors, highlight, math, query, link, mirror, image |
| `[[`, `#` / `@` | Internal bullet link, tag / mention completion |
| ⌘, | Settings |

Back and Forward restore the part of the page you were reading. If you scrolled away from the caret, typing in the editor brings the caret back into view. Zooming out one level shows the bullet you just left in its parent.

While editing the body of a code bullet, pasting a plain-text snippet keeps its indentation and internal line breaks in that bullet. Use Shift-Enter to add another line, or Enter to split the bullet. Copying and pasting whole outline bullets keeps their structure.

## Import, export and Trash

The File menu exports OPML, Markdown or plain text (the selection or the whole page) and opens the Trash, which keeps deleted bullets for 30 days.

Import OPML, Markdown and text files together, or preview a `.flowie` share package on its own: **Import a Copy** adds it as new bullets, **Update** merges changes into an earlier import. Flowie's OPML is standard OPML 2.0, plus a `flowie` namespace that keeps bullet IDs, links and mirrors across export and import.

## Search

Search terms: words, `"phrases"`, `-exclude`, `#tag`, `@person`, `is:done`, `is:open`, `is:todo`, `is:heading`, `is:quote`, `is:code`, `has:note`, `changed:7d` (`m`/`h`/`d`/`w`), `date:2026-11`, `date:today`, `before:2026-12-01`, `after:today`, `is:new`. Save a search from the header to run it later from `⌘K`.

## Markup

`**bold**`, `*italic*`, `~~strike~~`, `` `code` ``, `==highlight==`, `{red}colored{/}` (red, orange, yellow, green, blue, purple, gray), `[label](url)`, `[label](flowie:ID)` (link to a bullet), bare URLs, `#tags`, `@mentions`, dates `2026-11-17` (click to find bullets with that date), inline math `$e^{i\pi}+1=0$` and display math `$$\int_0^1 x\,dx$$` (previewed under the line while editing). Markup characters (and web link addresses) stay hidden while editing except around the cursor; links to other bullets always stay folded. `$5 and $6` stays plain text.

## Where data lives

| Build | Outline and settings |
|---|---|
| macOS (source, GitHub release zip or Homebrew) | `~/Library/Application Support/Flowie/` (`flowie.sqlite`, `settings.json`) |
| Mac App Store / TestFlight | `~/Library/Containers/flowie.spokey.cn/Data/Library/Application Support/Flowie/` |
| Windows | `%LOCALAPPDATA%\Flowie\` (`flowie.sqlite`, `settings.json`) |
| Linux | `$XDG_DATA_HOME/flowie/` or `~/.local/share/flowie/` |
| Browser | The site's origin private file system (OPFS), folder `flowie/` (`flowie.sqlite`, `images/`), plus `localStorage` (`flowie.config`) |

`FLOWIE_DB=/path/file.sqlite` opens another database. To move an outline into the App Store build, quit Flowie and copy `flowie.sqlite` and `settings.json` into its folder above, using Terminal.app. Upgrades back up the database first; see [Versioning](../dev/versioning.md#database-format-upgrades).
