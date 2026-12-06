# Using Flowie

The first launch opens a tutorial outline (Getting started, Examples and a full Manual); **Help → Flowie Tutorial** adds a fresh copy. **Settings** (`⌘,`) holds appearance, editor options, language and shortcuts: click a shortcut to change it, or `+` to add a key or mouse button.

In the [browser version](sync.md#in-a-browser-preview), shortcuts that the browser reserves use alternatives (for example `⌃⌘←` / `⌃⌘→` for back and forward); the in-window menu bar shows them all.

## Keyboard shortcuts

Shortcuts are shown for macOS. On Windows and Linux, ⌘ is Ctrl, and a few keys that Ctrl would clash with differ (for example ⌘⌥0–8 is Ctrl+Shift+0–8, colors are Alt+1–7, back and forward are Alt+← / Alt+→, math is Ctrl+M and mirror is Alt+M); **Settings → Shortcuts** lists every binding for your platform.

| Key | Action |
|---|---|
| Enter | New bullet (splits at the caret; in paragraphs, inserts a newline unless configured otherwise in Settings → Editor) |
| Shift-Enter | Line break inside the bullet or its note (the path, links and the window title show its first line) |
| ⌥Enter | Edit / leave the note (from the middle of a bullet, the text after the caret moves into the note); in a note, Enter on an empty last line starts the next bullet |
| Tab / Shift-Tab | Indent / outdent |
| Backspace at start | Merge into the bullet above |
| ⌘Enter | Complete (or check a to-do) |
| ⌘↑ / ⌘↓ | Collapse / expand |
| ⌃1 … ⌃4 / ⌃0 | Show 1–4 levels / expand all |
| ⌘] / ⌘[ / ⌘⇧H | Zoom in / out / home (or click a bullet / breadcrumb) |
| ⌘⌥↑ / ⌘⌥↓ | Scroll to the top / end of the page |
| Mouse back / forward, ⌘⌥← / ⌘⌥→ | Previous / next visited page (restores search and scroll position) |
| ⌘P | Go to: starred pages, saved searches, any bullet; a name that matches no bullet offers a new page on Home |
| ⌘⇧S | Star / unstar the page |
| ⌘⇧M | Move to… (an existing bullet or a new page on Home) |
| ⌘⌥⇧M | Mirror a bullet here (live copy: edits show in both places) |
| ⌘⇧K or `[[` | Link to another bullet, or to a new page on Home (backlinks show at the bottom of its page) |
| ⌘⇧↑ / ⌘⇧↓ | Move bullet |
| ⌘⇧Backspace | Delete bullet (kept in Trash for 30 days) |
| ⌘D | Duplicate the bullet (with its children) right below |
| Esc | Select whole bullets; Shift-↑/↓ or dragging across rows extends |
| Home / End (macOS also ⌘← / ⌘→, ⌃A / ⌃E) | Jump to line start / end (Shift extends selection) |
| PgUp / PgDn (Shift extends selection) | Scroll or jump by one page |
| `/` (or `、` from a Chinese input method) | Command menu: block types, colors, highlight, math, date, link, mirror, move |
| `#` / `@` | Tag / mention completion |
| ⌘⌥0–8 | Bullet, H1, H2, H3, text, to-do, numbered, quote, code block |
| ⌘B ⌘I ⌘E ⌃⌘M ⌘K ⌘⇧Y | Bold, italic, code, math, link, highlight |
| ⌘⌃1–7 / ⌘⌃0, ⌘⌃C | Text color (red … gray) / no color, cycle colors |
| ⌘⌥I | Insert an image (PNG, JPEG, GIF, WebP or SVG) |
| ⌘F, ⌘G / ⌘⇧G | Search, next / previous match |
| ⌘⇧D | Today's journal page |
| ⌘⇧C | Calendar (click a day: its journal page; ⌥-click: bullets dated that day) |
| ⌘O | Show / hide completed |
| ⌃⌘W | Content width: narrow, medium or full (cycles) |
| ⌘Z / ⌘⇧Z | Undo / redo |
| ⌘⇧I / ⌘⇧E | Import (OPML, Markdown, text — Workflowy exports work) / export Markdown |
| ⌘⌥E | Export a `.flowie` share package |
| ⌘⌥⌫ (Ctrl+Shift+Delete on Windows and Linux) | Trash |
| ⌘, | Settings |

Back and Forward restore the part of the page you were reading. If you scrolled away from the caret, typing in the editor brings the caret back into view. Zooming out one level shows the bullet you just left in its parent.

While editing the body of a code bullet, pasting a plain-text snippet keeps its indentation and internal line breaks in that bullet. Use Shift-Enter to add another line, or Enter to split the bullet. Copying and pasting whole outline bullets keeps their structure.

## Import, export and Trash

The File menu exports OPML, Markdown or plain text (the selection or the whole page) and opens the Trash, which keeps deleted bullets for 30 days.

Import OPML, Markdown and text files together, or preview a `.flowie` share package on its own: **Import a Copy** adds it as new bullets, **Update** merges changes into an earlier import. Flowie's OPML is standard OPML 2.0, plus a `flowie` namespace that keeps bullet IDs, links and mirrors across export and import.

## Search

Search terms: words, `"phrases"`, `-exclude`, `#tag`, `@person`, `is:done`, `is:open`, `is:todo`, `is:heading`, `is:quote`, `is:code`, `has:note`, `changed:7d` (`m`/`h`/`d`/`w`), `date:2026-11`, `date:today`, `before:2026-12-01`, `after:today`, `is:new`. Save a search from the header to run it later from `⌘P`.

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
