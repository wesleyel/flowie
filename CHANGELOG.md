# Changelog

All notable changes to Flowie are documented in this file.

Each version's section becomes its [GitHub release](https://github.com/wesleyel/flowie/releases)
notes (`scripts/release/release-notes.sh`). Release candidates (`X.Y.Z-rc.N`) are GitHub
prereleases. Each release candidate lists only what changed since the previous
candidate; the final release summarizes all changes from its candidates. The `flowie`
Homebrew cask follows the newest version, including candidates.

## [Unreleased]

## [1.2.2] - 2026-12-09

### Changed

- **Faster sync catch-up on large outlines**: records fetched from another device are now merged and applied to the outline once per batch instead of rebuilding the outline's structure once per record, so a first sync or a large remote change no longer freezes the window. Text, note, and completion edits from another device no longer rebuild the outline's structure at all, and the open page redraws only the rows they changed instead of laying out the whole page again.
- **Incremental outline edits with mirrors in the outline**: creating, moving, deleting, indenting, and folding bullets on large pages now updates only the affected rows even when the outline contains a mirror elsewhere (such as the one in the tutorial); only edits that bring a mirror's rows into view lay out the page again.
- **Incremental updates for edits from outside the page**: bullets created, moved, deleted, or folded by the MCP agent, an import, another window, or another device now update only the affected rows of the open page instead of laying out the whole outline again; following the agent's edits no longer resets the page and its row heights after every change.
- **Edits after a sync conflict stay fast**: once two devices had deleted a bullet on one side and added under it on the other, or moved two bullets under each other, every later create, move, delete, restore, undo, and remote move rebuilt the outline's structure on large outlines. Now only edits that touch those bullets do.
- **Faster bulk edits on wide pages**: deleting, indenting, outdenting, or moving many selected bullets under a parent with thousands of children no longer rescans all of that parent's children for each bullet; deleting 18,000 bullets one by one is about 20 times faster.
- **Less redrawing after opening large pages**: after opening, zooming into, or searching a page with many thousands of bullets, Flowie no longer redraws the whole window for a second or more while it estimates row heights; it finishes the estimates between frames, and measures text widths with much cheaper lookups.
- **Search results update in place**: while a search is open, edits from the MCP agent, imports, other windows, or other devices, undo, and expanding or collapsing a result now update only the affected results instead of searching the whole outline again in one go; larger changes search again in the background and keep your scroll position.
- **Quick find stays quick after many edits**: Go To (⌘K), Move To, and `[[` links now keep their prepared outline through thousands of edits and large moves, instead of preparing it again after a few dozen changed bullets.
- **Lighter tag and link completion**: the index behind `#`, `@`, and `[[` completion no longer keeps a second copy of every bullet's text, so it is built faster and uses far less memory on large outlines.
- **Quick find searches in the background**: on large outlines, Go To (⌘K) and `[[` links now search on a background thread, so typing in the field never waits for the search.
- **Long numbered lists draw faster**: each numbered bullet's number is now counted once per change instead of on every frame for every visible row, and the iPhone and iPad app no longer slows down quadratically when opening a page with a long numbered list.
- **Bulk edits update the page in place**: pasting, indenting, moving, or deleting hundreds of bullets at once, undoing such an edit, and large imports or MCP agent batches now update only the affected rows instead of laying out the whole page again.
- **Indexes catch up instead of starting over**: after more than a few hundred bullets change (an import, a sync batch, emptying the Trash), quick find, tag and link completion, inline queries, and row heights now update just the bullets that changed instead of rebuilding from the whole outline.
- **Browser version saves less often while you type**: the browser version now saves the outline once typing pauses (at least every two seconds while it continues) instead of copying the whole database after every keystroke, and a burst of saves no longer piles up copies in memory. Leaving or hiding the tab still saves at once, and an interrupted save no longer leaves an empty file.
- **Sync saves in fewer, larger steps**: on the desktop, the bullets a sync batch brings in and what sync remembers about them are now saved together in one database transaction, instead of two transactions per bullet.
- **Synced outlines open faster and use less memory**: what sync remembers about each bullet is now read only when sync needs it, instead of decoding it for every bullet when the outline opens and keeping the decoded copies in memory.
- **Catching up with a sync server is faster**: while a device catches up (a first sync, or after time offline), it now downloads the next batch of changes while it merges the current one, instead of waiting for each merge to finish first.
- **Desktop app starts sooner with a large outline**: the desktop app now reads the outline while the rest of the app starts up, instead of waiting for it before starting anything else.
- **Pages linked from many bullets stay fast**: the “Linked from” and “Mirrored in” lists under a page now show the first 50 entries, with “Show more” for the rest, instead of laying out every entry each time the page redraws.

### Fixed
- **Date searches are as fast as text searches**: `date:`, `before:` and `after:` searched a large English outline more than ten times slower than typing the date itself, because every bullet with a hyphen was read in full for dates. Only bullets with something shaped like a date are read now, and `date:` skips any bullet that doesn't contain the date at all.
- **Search no longer shows the bullet you were editing when it doesn't match**: starting a search while the caret was in a bullet always listed that bullet among the results. Now it shows only if it matches; a bullet you edit from the results still stays while your edit makes it stop matching.
- **Quick capture window on Windows has no dark outline**: Windows 11 drew a square dark frame around the rounded quick capture panel. The frame is gone, and the panel draws its own rounded edge.

- **Following the agent's edits on long pages**: when the agent writes a bullet far down the open page, such as inside a folded branch, Flowie now scrolls all the way to it instead of stopping partway.

## [1.2.1] - 2026-12-08

### Changed

- **Large-outline startup, memory density, import, purge, and SQLite write throughput**: opening large outlines now packs node records into a dense contiguous store with a compact 5-byte-per-bucket index and sparse live-children overrides (cutting 250k-node resident memory by ~100 MB) and builds topology and reverse indexes in a single zero-clone pass without allocating empty leaf child lists; wide-parent imports and permanent Trash purges update sibling lists in batch instead of `O(K²)` relisting, and SQLite saves sort clustered `WITHOUT ROWID` writes by `NodeId` into multi-row column-preserving upserts.
- **SIMD search, monotonic search refinement, and branch-and-bound Quick Jump / `[[` completion**: substring matching now uses `memchr` SIMD scanning, `Ctrl+F` filtering caches parent slices per batch and refines prior search results directly when typing monotonically stricter queries, and `⌘K` / `[[` completion uses a bucket-sorted flat corpus with bitflag label prefiltering that stays warm across local structural edits (`Enter`, delete, move, and indent).
- **Incremental structural outline splices, lazy block-drag payloads, and cross-view typing budgets**: local bullet creation, deletion, reordering, undo/redo, and branch expand/collapse on large unfiltered pages now splice visible rows and chunked `scrollmap` height sums in place without re-flattening the full outline; `⌘A` full-outline selection resolves drag targets lazily instead of scanning rows during paint, off-screen jumps use tree-order binary lookup without eagerly building a full display map, external text edits update `NodePage` in `O(1)`, active typing frames yield background height refinement, and `{{query …}}` defers match-set hashing.

### Fixed

- **Outline scrolling below tall multi-line formulas**: creating or moving across visible bullets beneath two consecutive tall rows (such as multi-line `aligned` display formulas) no longer jumps the viewport upward and pins the active bullet to the bottom edge of the window.
- **Caret movement across internal link capsules on math lines**: stepping the caret right or left past an internal `[[…]]` link capsule on a row containing a folded `$…$` or `$$…$$` formula now lands cleanly right after the capsule instead of visually skipping the first character following the link.
- **Drag-and-drop hit-testing, multi-bullet drag, and cancellation on large outlines**: dragging bullets now uses a single page-level viewport hit-tester (staying smooth on 250k+ expanded rows without freezing in narrow-column side margins, disabling drag in filtered search views, and auto-scrolling near the top and bottom viewport edges), moves all selected subtrees together when dragging a block selection, and cancels cleanly on `Esc`, right-click, or window focus loss.
- **Keyboard selection to note boundaries**: pressing `Shift+↑` on the first line of a note or `Shift+↓` on the last line of a note now extends the selection cleanly to the start or end of the note while keeping note editing isolated from multi-bullet block selection.
- **Dropping or indenting bullets around mirrors**: moving or indenting a bullet under a mirror now places it into the mirror's source (unfolding both the mirror and its source instead of hiding the bullet), blocks direct or chained mirror-source cycles, and keeps outdented drops below virtual mirror children on the current page instead of jumping to the source's branch.
- **Row-index lookup stability across edits on huge outlines**: single-bullet inserts, deletes, and animations on 250k+ expanded outlines now update a chunked block-offset display index incrementally instead of discarding the index and falling back to full-outline linear scans.

## [1.2.0] - 2026-12-08

### Added

- **Command palette with ⌘⇧K** (Ctrl+Shift+K on Windows and Linux, or typing `>` in `⌘K` Go to):
  - Searches and runs any built-in or custom command in a compact card with aligned keycap badges, inline group labels, and live toggle states.
  - `/` slash commands also display their active keyboard shortcuts.
- **Global Quick Capture floating panel**: press `⌘⇧Space` on macOS or `Ctrl+Shift+Space` on Windows and Linux (or run `flowie --capture`, use the system tray menu, or choose **File → Quick Capture…**) to summon a frameless Spotlight-style capture card over your active display without disturbing the main window, with custom global shortcut recording in **Settings → Shortcuts**:
  - Powered by an embedded `NodePage` outliner editor with multi-bullet splitting (`Enter`), soft line breaks (`Shift+Enter`), hierarchy indentation (`Tab` / `Shift+Tab`), inline Markdown and LaTeX live math preview, `/` slash commands and templates, `[[` internal page links, `#tag` and `@mention` autocomplete, isolated local undo history (`⌘Z` / `Ctrl+Z`), and native vertical scrolling with a bottom-pinned action bar.
  - Switch destinations across **Today's Journal**, **Home**, and **Starred** pages (`⌘L` / `Ctrl+L`), **Save** (`⌘Enter` / `Ctrl+Enter`) as one atomic undo step into the target page, **Save & Open** (`⌘⇧Enter` / `Ctrl+Shift+Enter`), clear the draft (`⌘Backspace` / `Ctrl+Backspace`), or press `Esc` / click away to close with automatic draft preservation.
  - Supports native Linux global hotkeys across X11 (`x11rb`) and Wayland desktops implementing the XDG `GlobalShortcuts` portal (KDE Plasma, GNOME 48+, Hyprland), guiding users to bind `flowie --capture` on sessions where the portal is unavailable.
- **Outline sidebar with ⌘\\** (Ctrl+\\ on Windows and Linux): toggles a resizable virtualized sidebar with a **Starred** section and an **Outline** tree ordered from Home (pages with children and starred pages), keeping its own local expand/collapse state without changing outline folding.
- **Templates in `/` menu, custom names, `/` abbreviations, and template manager**: mark any single-line or multi-line bullet or subtree as a template from its context menu or the Outline menu, give it a custom display name and `/` trigger abbreviation (for example `/align`, synced across desktop and iOS `/` completions), and insert a fresh copy via `/` with automatic `{{date}}` (or `{{today}}`), `{{time}}`, `{{datetime}}`, `{{tomorrow}}`, and `{{weekday}}` expansion across bullets and notes. Filter templates with `is:template` / `-is:template` in search and `{{query …}}`, and open **Outline → Manage Templates…** (or `/templates`, or click a row's `Template` badge) to jump to template bullets, rename them, or remove template status without deleting the bullet.
- **Embedded queries with `{{query …}}` and in-place pagination**: write a bullet whose text is `{{query …}}` (or insert via `/query`) to render live search results inline with direct to-do checkboxes and one-click navigation; queries with more than 20 matches display the exact count and paginate inline (`‹ Prev` / `Next ›`) alongside **Show all matches →**.
- **Inline capsule interactions, alias editing, and automatic link label sync**:
  - Single-clicking an internal link capsule while editing selects the full atom cleanly (`⌘C` copies the live link, `⌘⇧C` copies the plain display name, `Backspace`/`Delete` selects on the first press and removes on the second, and `⌘`-click / `Ctrl`-click opens the target).
  - Double-clicking, pressing `Enter`/`F2`/`⌘⌥K` on a selected link, or right-clicking any capsule (in display or edit mode) opens an anchored **display-name editor** (with one-click reset to target title, open, and unlink actions) or a **capsule context menu** across links, `#tags`, `@mentions`, dates, and inline code.
  - Hovering an internal link capsule shows its preview card in both display and edit modes, and renaming a bullet automatically updates default `[[…]]` link labels pointing to it (across direct edits and MCP updates) while preserving custom display aliases.
- **Chinese `【【` / `【【】` reference trigger**: typing `【【` (or `【【】`, `[【`, `【[`) in Chinese input methods automatically normalizes to `[[` and consumes auto-paired closing brackets when confirming a link.
- **Typewriter mode with ⌘⌥T** (Alt+Shift+T on Windows and Linux): keeps the line you are typing near the vertical center of the window while still letting you scroll freely with the trackpad or mouse wheel.
- **Reading mode with ⌘⌥R** (Alt+Shift+R on Windows and Linux): locks text editing, drag reordering, and structural shortcuts so you can read, fold, check off to-dos, follow links, and search without accidental changes.
- **Copy as plain text with ⌘⇧C** (Ctrl+Shift+C on Windows and Linux): copies the selected text, the bullet being edited, or selected subtrees without Markdown formatting or list prefixes, while keeping notes and nested indentation.
- **Display math alignment and `ParseError` diagnostic badge**: Settings → Editor lets you align `$$…$$` display formulas to the center (default) or left; formulas repaired by fault-tolerant rendering (such as a missing closing brace or missing argument, even when rendered in place without red tokens) display a warning icon next to the formula in outline rows, live edit previews, and footer backlinks that opens a diagnostic card on hover or click.
- **Built-in light, dark, and eye-care themes**: adds curated built-in themes across light (**Flowie Light**, **Celadon Eye-Care**, **Nordic Daylight**, **Gruvbox Light**, **Rosé Pine Dawn**, **High Contrast Light**) and dark (**Flowie Dark**, **Candlelight Eye-Care**, **Everforest Dark**, **Catppuccin Mocha**, **Tokyo Night**, **High Contrast Dark**) appearances, selectable via live preview cards in **Settings → Appearance**.
- **Inline child expansion in search and backlinks**: search hits, context ancestors, and backlinks with children show a disclosure chevron so you can inspect nested sub-bullets in place without leaving the page or changing saved fold states.
- **Desktop CLI `--help`, `--version`, and strict argument validation**: running `flowie` from the command line now supports `--help` and `--version` and reports unknown flags or malformed arguments cleanly.
- **iOS app**:
  - **JSON-driven light, dark, and eye-care themes**: twelve built-in light, dark, and eye-care themes loaded from a bundled JSON catalog matching Desktop 1:1, with live light and dark theme swatch cards in Settings.
  - **Calendar picker and warm paper palette**: Monday-first month calendar showing rings for journal pages and dots for dated bullets, paired with warm-paper light and deep-ink dark theme tokens.
  - **Rich blocks, duplication, and text colors**: headings, interactive to-dos, numbered items, quotes, code cards, paragraphs, subtree duplication, soft line breaks, and seven semantic text colors.
  - **Inline completions, synced template abbreviations, and mirrors**: type `/` (or `、`), `[[`, `#`, or `@` for block commands, templates (displaying custom names and `/` abbreviations synced from desktop), page links, tags, and mentions, and create live mirrors of any bullet.
  - **Images, SVG, and multi-select**: attach photos and files with inline thumbnails and vector SVG rendering, and batch-complete, indent, outdent, move, duplicate, or delete selected bullets in one undo step.
  - **Import/export, `.flowie` packages, and tolerant RaTeX math**: Markdown, plain text, OPML, `.flowie` packages with three-way conflict resolution, and inline `$…$` / `$$…$$` formula rendering with fault-tolerant in-place highlighting for malformed LaTeX.
  - **First-launch onboarding tutorial**: new installs seed a concise bilingual hands-on guide covering mobile gestures, the `Aa` format grid, links, live mirrors, templates, LaTeX math, quick capture, and iCloud sync (automatically discarded if a first sync pulls an existing outline, and re-openable anytime from **Settings → Flowie Tutorial**).

### Changed

- **Keyboard shortcuts and Format menu**: streamlines default bindings into symmetric cross-platform pairs (`⌘` is `Ctrl` on Windows and Linux):
  - **Jump & Commands**: **Go to…** moves from `⌘P` to `⌘K`, paired with `⌘⇧K` **Command Palette** (`[[` inserts bullet links inline).
  - **Inline formatting**: **Inline Code** (`⌘E`) pairs with **Math** (`⌘⇧E`, formerly `⌃⌘M` / `Ctrl+M`), and **Link** moves from `⌘K` to `⌘⌥K` (`Alt+K` on Windows and Linux).
  - **Navigation & focus**: **Today's Journal** moves from `⌘⇧D` to `⌘⇧T` alongside `⌘⇧H` **Go Home**; **Reading / Typewriter Mode** use `⌘⌥R` / `⌘⌥T` (`Alt+Shift+R` / `Alt+Shift+T` on Windows and Linux).
  - **Folding & copying**: **Show 1–3 Levels / Expand All** moves from `⌃1–4` / `⌃0` to `⌘⌥1–3` / `⌘⌥0` (`Alt+1–3` / `Alt+0` on Windows and Linux), and **Copy** (`⌘C`) pairs with **Copy as Plain Text** (`⌘⇧C`).
  - **Modifier order, defaults, and submenus**: shortcut badges always place `⌘` / `Ctrl` first (`⌘ ⌥ ⇧ ⌃`); low-frequency actions (colors, block types, highlight, mirror, link to bullet, show/hide completed, content width, star, calendar, import/export, insert image, Trash) stay unbound by default and remain customizable in **Settings → Shortcuts**; **Text Color** and **Block Type** move into submenus under **Format**; page-scoped navigation shortcuts also work across Settings, Trash, and What's New (with `Esc` handling active shortcut recording and modals first).
- **Unified panel icons, color swatches, and action registry**:
  - Shares one Lucide action-icon set across `/`, bullet and text context menus, Settings, and Go to / Command Palette, with live theme palette dots for text color commands.
  - Settings → Shortcuts search also matches command aliases, and custom `settings.json` bindings display consistent labels, icons, and keycaps everywhere.
- **Inline pills, concept-stem link labels, and tolerant live math**:
  - `#tags`, `@mentions`, and ISO dates (`YYYY-MM-DD`) render as rounded pills without shifting character widths when editing, and past dates on open to-dos highlight as overdue.
  - `[[` link insertion extracts concise concept stems before `：` / `: ` / ` — ` or breaks at punctuation boundaries instead of cutting mid-word at 48 characters, while non-editing view visually caps long link pills at 28 characters with `…` (full text remains editable and visible on hover).
  - Formulas (`$…$` and `$$…$$`) stay typeset while editing the rest of a bullet and expand to raw LaTeX with a live rendered preview strip below the line when the cursor or selection touches them; malformed or half-typed LaTeX renders in place across desktop, browser, and iOS with only the broken fragment in red instead of collapsing to raw source or an all-red error.
- **Backlinks, breadcrumbs, and leaf-link navigation**:
  - Clicking a backlink's text or an internal link to a nested leaf bullet opens its parent page and highlights the bullet in context instead of zooming into an empty page (clicking a backlink's dot still zooms in).
  - Backlinks group by parent path, render rich formatting wrapped across multiple lines with a 4-line default clamp, a **Show more** / **Show less** toggle for long items, and hover preview cards (hiding notes unless the link itself is in the note); references popovers wrap across 3 lines; breadcrumbs use available horizontal width before truncating.
- **Large-outline and browser performance**:
  - **Quick jump, search, and inline completion**: faster tree traversal and case-insensitive matching across hundreds of thousands of items, incremental `#`, `@`, and async `QuickFind` `[[` completion, and direct tree indexing for `{{query …}}` bullets so typing and structural edits on 250k-node outlines avoid full-outline scans.
  - **Incremental undo/redo, bulk fold, and search edits**: `⌘Z` / `⌘⇧Z` updates tree topology incrementally and skips full-page rebuilds when completion state is unchanged, folds and unfolds without cloning node records, and updates active search results incrementally on insert, indent, or delete.
  - **Browser app**: loads web fonts as cached static assets instead of embedding them in the WebAssembly binary and optimizes module size while keeping full offline PWA support.
- **iOS navigation, editing bar, and iPad layout**:
  - **Floating shell and quick capture**: constant-position floating top bar, thumb-reachable bottom pill (**Today**, **Up**, **Jump**), a **+** capture button that records to Today without leaving your page, and a bottom-input jump & command sheet.
  - **Editing bar and command grid**: hides floating navigation chrome while typing, centers the active bullet above the keyboard, and replaces scrolling toolbars with a fixed seven-key pill and a `4×3` command and format grid.
  - **Width-driven layout and gestures**: switches between compact single-pane, centered `680pt` column, and landscape two-pane layouts by window width, keeps left-pane context steady when opening into the right pane, and folds or unfolds a level on iPhone with a two-finger pinch.
  - **Hardware keyboard**: aligns shortcuts with the desktop (`⌘K` / `⌘⇧K` jump and commands, `⌘N` quick capture, `⌘⇧T` / `⌘⇧H` Today and Home, `⌘]` / `⌘[` zoom in and out, `⌘⌥←` / `⌘⌥→` back and forward, `⌘⌃←` / `⌘⌃→` pane focus, `⌘\` sidebar, `⌘⌥1–3` / `⌘⌥0` fold levels, `⌘↑` / `⌘↓` and `⌘⇧↑` / `⌘⇧↓` fold and move, and `⌘E` / `⌘⇧E` / `⌘⌥K` inline code, math, and link).
- **Simplified interactive tutorial and `flowie.org`**: rewrites the built-in tutorial into **Quick start**, **Interactive labs** (with live `{{query …}}` and `/` template playgrounds), **Example setups**, and **Reference & full documentation**, while bringing bilingual guides, engineering blog posts, downloads, RSS changelog, and the browser preview (`/app/`) together at <https://flowie.org>.

### Fixed

- **Multi-line paste and Markdown round-trips**: pasting multi-line text into quotes, paragraphs, notes, or `$…$` / `$$…$$` formulas (or pasting a left-aligned fenced multi-line `$$…$$` equation) stays in one block without downgrading quote or paragraph types, and Markdown export/import preserves fenced multi-line display math, blockquotes, and `Shift-Enter` line breaks without letting unclosed or mid-line `$$` literals swallow sibling or child bullets.
- **Command palette, Go to, and search keyboard isolation**: pressing `Enter` in the command palette, Go to (`⌘K`), page search, or package export no longer bubbles `Enter` to split the underlying bullet, and pressing `Esc` in Settings search clears the filter first before closing Settings on a second press.
- **Large-outline block selection and search stability**: selecting bullets (such as pressing `Esc`, `⌘A`, Shift-arrow, or recoloring) or filtering search results on pages with more than 4,096 visible rows no longer crashes with a re-entrant list borrow, and block selections reconcile cleanly when rows are filtered or hidden.
- **Inline math, multi-line math errors, and currency**: unfocusing an incomplete or invalid multi-line `$$…$$` formula renders the error source across lines without crashing, and currency amounts like `$5` no longer swallow surrounding prose when followed by a `$…$` formula on the same line (including in unspaced Chinese text).
- **Mirrors, block kinds, numbered lists, and multi-select boundaries**: mirrors resolve and update their block kind via the source bullet instead of keeping stale local kinds, numbered list ordinals and image preview captions stay accurate, multi-root resolution deduplicates mirrors cleanly, and multi-bullet indent/outdent/move validates the whole selection before mutating the tree.
- **Inline formatting, Code-block guards, and word/grapheme editing**: blocks inline styling and `[[` links inside `Code` blocks, seals undo steps around formatting/color/cut actions, fixes nested `***` and `$`/`$$` delimiter toggling, makes column/word navigation and deletion grapheme- and span-safe across `{color}…{/}` tokens and title/note movement, and preserves unknown `{{…}}` tokens when inserting directives.
- **Search visibility, note focus, and date validation**: zooming clears active search, outdenting or editing in search keeps active rows visible, note focus survives undo/focus changes, completed subtrees stay consistently hidden across outline/search/`{{query …}}` (while honoring `is:done`), and date queries and calendar dots validate Gregorian dates and scan bullet notes.
- **Templates, Quick Capture, i18n, and headless/IPC debug API**: template manager strips leading `/` and warns on duplicate abbreviations; Quick Capture binds its chords ahead of `edit.delete_word` and defers keyboard submission to prevent re-entrancy panics; language switching refreshes active `TextField` placeholders and omits unbound `()` shortcut hints; headless screenshot/IPC fixes theme resolution, geometry validation, wheel-scroll settling, and trash restore by ID/prefix.
- **Browser emulated HiDPI scaling**: preserves full CSS logical viewport dimensions and Retina canvas backing resolution when `devicePixelRatio` is overridden in browser DevTools Device Mode or automated HiDPI viewports, preventing 2x layout magnification and pointer hit-test offset.
- **iOS safe areas, outline geometry, keyboard bar, sheets, and SVG**: extends full-bleed backgrounds across safe areas without clipping, shifts active lines clear of inline completion popups, smooths floating top-bar scroll attenuation, pins the Format tile's `Aa` symbol on Chinese locales, raises Rosé Pine Dawn muted/accent tokens to WCAG AA (`>= 4.5:1`) across Desktop and iOS, pixel-snaps baselines with Songti SC journal serif fallback, stabilizes the keyboard accessory bar and 375pt format labels, adds recursive `<tspan>` layout and adaptive dark-mode surfaces in the SVG renderer, unifies `FlowieTheme` `36pt` sheets, fixes calendar `LazyVGrid` IDs and 6-week scrolling, and refines Jump detents and `UndoToast` styling.
- **Desktop settings, overlays, controls, and outline layout**: keeps Settings width independent of outline content width with real bottom scroll padding, moves `← Back` to the leading side across secondary pages, fixes shortcut recording pills and duplicate context-menu IDs, adds a clear-color swatch in Format menu, adapts `on_accent` and dark-mode toggle/checkbox contrast, borders high-contrast cards, enforces concentric inner radii and ellipsis truncation, aligns top bar/title/bullets/backlinks/gutters/sidebar resize layering, keeps multi-word and CJK inline pills continuous on `$…$` lines, and frames responsive images cleanly.
- **Zooming out and large-outline scrolling**: jumping back across multiple levels preserves earlier parent scroll positions, zooming out to an unvisited parent positions the returned bullet near the upper third without title-snap drift, scrolling upward pre-measures nearby rows so crossing wrapped paragraphs never jumps, and background height refinement no longer wakes or shifts the scrollbar.

## [1.2.0-rc.1] - 2026-12-07

### Added

- **Command palette with ⌘⇧K** (Ctrl+Shift+K on Windows and Linux, or typing `>` in `⌘K` Go to):
  - Searches and runs any built-in or custom command in a compact card with aligned keycap badges, inline group labels, and live toggle states.
  - `/` slash commands also display their active keyboard shortcuts.
- **Outline sidebar with ⌘\\** (Ctrl+\\ on Windows and Linux): toggles a resizable sidebar with a **Starred** section and an **Outline** tree ordered from Home (pages with children and starred pages), keeping its own local expand/collapse state without changing outline folding.
- **Templates in `/` menu**: mark any bullet or subtree as a template from its context menu or the Outline menu, then insert a fresh copy via `/` with automatic `{{date}}` (or `{{today}}`), `{{time}}`, `{{datetime}}`, `{{tomorrow}}`, and `{{weekday}}` expansion across bullets and notes.
- **Embedded queries with `{{query …}}`**: write a bullet whose text is `{{query …}}` (or insert via `/query`) to render live search results inline with direct to-do checkboxes and one-click navigation.
- **Typewriter mode with ⌘⌥T** (Alt+Shift+T on Windows and Linux): keeps the line you are typing near the vertical center of the window while still letting you scroll freely with the trackpad or mouse wheel.
- **Reading mode with ⌘⌥R** (Alt+Shift+R on Windows and Linux): locks text editing, drag reordering, and structural shortcuts so you can read, fold, check off to-dos, follow links, and search without accidental changes.
- **Copy as plain text with ⌘⇧C** (Ctrl+Shift+C on Windows and Linux): copies the selected text, the bullet being edited, or selected subtrees without Markdown formatting or list prefixes, while keeping notes and nested indentation.
- **Display math alignment**: Settings → Editor lets you align `$$…$$` display formulas to the center (default) or left.
- **Built-in light, dark, and eye-care themes**: adds curated built-in themes across light (**Flowie Light**, **Celadon Eye-Care**, **Nordic Daylight**, **Gruvbox Light**, **Rosé Pine Dawn**, **High Contrast Light**) and dark (**Flowie Dark**, **Candlelight Eye-Care**, **Everforest Dark**, **Catppuccin Mocha**, **Tokyo Night**, **High Contrast Dark**) appearances, selectable via live preview cards in **Settings → Appearance**.
- **Inline child expansion in search and backlinks**: search hits, context ancestors, and backlinks with children show a disclosure chevron so you can inspect nested sub-bullets in place without leaving the page or changing saved fold states.
- **iOS app**:
  - **JSON-driven light, dark, and eye-care themes**: twelve built-in light, dark, and eye-care themes loaded from a bundled JSON catalog matching Desktop 1:1, with live light and dark theme swatch cards in Settings.
  - **Calendar picker and warm paper palette**: Monday-first month calendar showing rings for journal pages and dots for dated bullets, paired with warm-paper light and deep-ink dark theme tokens.
  - **Rich blocks, duplication, and text colors**: headings, interactive to-dos, numbered items, quotes, code cards, paragraphs, subtree duplication, soft line breaks, and seven semantic text colors.
  - **Inline completions and mirrors**: type `/` (or `、`), `[[`, `#`, or `@` for block commands, templates, page links, tags, and mentions, and create live mirrors of any bullet.
  - **Images, SVG, and multi-select**: attach photos and files with inline thumbnails and vector SVG rendering, and batch-complete, indent, outdent, move, duplicate, or delete selected bullets in one undo step.
  - **Import/export, `.flowie` packages, and RaTeX math**: Markdown, plain text, OPML, `.flowie` packages with three-way conflict resolution, and inline `$…$` / `$$…$$` formula rendering.

### Changed

- **Keyboard shortcuts and Format menu**: streamlines default bindings into symmetric cross-platform pairs (`⌘` is `Ctrl` on Windows and Linux):
  - **Jump & Commands**: **Go to…** moves from `⌘P` to `⌘K`, paired with `⌘⇧K` **Command Palette** (`[[` inserts bullet links inline).
  - **Inline formatting**: **Inline Code** (`⌘E`) pairs with **Math** (`⌘⇧E`, formerly `⌃⌘M` / `Ctrl+M`), and **Link** moves from `⌘K` to `⌘⌥K` (`Alt+K` on Windows and Linux).
  - **Navigation & focus**: **Today's Journal** moves from `⌘⇧D` to `⌘⇧T` alongside `⌘⇧H` **Go Home**; **Reading / Typewriter Mode** use `⌘⌥R` / `⌘⌥T` (`Alt+Shift+R` / `Alt+Shift+T` on Windows and Linux).
  - **Folding & copying**: **Show 1–3 Levels / Expand All** moves from `⌃1–4` / `⌃0` to `⌘⌥1–3` / `⌘⌥0` (`Alt+1–3` / `Alt+0` on Windows and Linux), and **Copy** (`⌘C`) pairs with **Copy as Plain Text** (`⌘⇧C`).
  - **Modifier order, defaults, and submenus**: shortcut badges always place `⌘` / `Ctrl` first (`⌘ ⌥ ⇧ ⌃`); low-frequency actions (colors, block types, highlight, mirror, link to bullet, show/hide completed, content width, star, calendar, import/export, insert image, Trash) stay unbound by default and remain customizable in **Settings → Shortcuts**; **Text Color** and **Block Type** move into submenus under **Format**.
- **Unified panel icons, color swatches, and action registry**:
  - Shares one Lucide action-icon set across `/`, bullet and text context menus, Settings, and Go to / Command Palette, with live theme palette dots for text color commands.
  - Settings → Shortcuts search also matches command aliases, and custom `settings.json` bindings display consistent labels, icons, and keycaps everywhere.
- **Inline pills and cursor-aware math folding**:
  - `#tags`, `@mentions`, and ISO dates (`YYYY-MM-DD`) render as rounded pills without shifting character widths when editing, and past dates on open to-dos highlight as overdue.
  - Formulas (`$…$` and `$$…$$`) stay typeset while editing the rest of a bullet and expand to raw LaTeX only when the cursor or selection touches them, replacing the separate preview bar below the bullet.
- **Backlinks and leaf-link navigation**:
  - Clicking a backlink's text or an internal link to a nested leaf bullet opens its parent page and highlights the bullet in context instead of zooming into an empty page (clicking a backlink's dot still zooms in).
  - Backlinks group by parent path and show a single-line snippet centered around the link, hiding notes unless the link itself is in the note.
- **Large-outline and browser performance**:
  - **Quick jump and search**: faster tree traversal and case-insensitive matching across hundreds of thousands of items.
  - **Bulk fold and search edits**: folds and unfolds without cloning node records, and updates active search results incrementally on insert, indent, or delete.
  - **Inline completion**: incrementally caches `#`, `@`, and `[[` indices so menus open without rescanning large outlines on every keystroke.
  - **Browser app**: loads web fonts as cached static assets instead of embedding them in the WebAssembly binary and optimizes module size while keeping full offline PWA support.
- **iOS navigation, editing bar, and iPad layout**:
  - **Floating shell and quick capture**: constant-position floating top bar, thumb-reachable bottom pill (**Today**, **Up**, **Jump**), a **+** capture button that records to Today without leaving your page, and a bottom-input jump & command sheet.
  - **Editing bar and command grid**: hides floating navigation chrome while typing, centers the active bullet above the keyboard, and replaces scrolling toolbars with a fixed seven-key pill and a `4×3` command and format grid.
  - **Width-driven layout and gestures**: switches between compact single-pane, centered `680pt` column, and landscape two-pane layouts by window width, keeps left-pane context steady when opening into the right pane, and folds or unfolds a level on iPhone with a two-finger pinch.
  - **Hardware keyboard**: aligns shortcuts with the desktop (`⌘K` / `⌘⇧K` jump and commands, `⌘N` quick capture, `⌘⇧T` / `⌘⇧H` Today and Home, `⌘]` / `⌘[` zoom in and out, `⌘⌥←` / `⌘⌥→` back and forward, `⌘⌃←` / `⌘⌃→` pane focus, `⌘\` sidebar, `⌘⌥1–3` / `⌘⌥0` fold levels, `⌘↑` / `⌘↓` and `⌘⇧↑` / `⌘⇧↓` fold and move, and `⌘E` / `⌘⇧E` / `⌘⌥K` inline code, math, and link).
- **Website, documentation, and blog at `flowie.org`**: brings English and Chinese user and build guides, engineering posts, downloads, the changelog with RSS, and the browser preview (`/app/`) together at <https://flowie.org>.

### Fixed

- **Browser emulated HiDPI scaling**: preserves full CSS logical viewport dimensions and Retina canvas backing resolution when `devicePixelRatio` is overridden in browser DevTools Device Mode or automated HiDPI viewports, preventing 2x layout magnification and pointer hit-test offset.
- **iOS safe areas, outline geometry, keyboard bar, and SVG**: extends full-bleed backgrounds across safe areas without clipping, shifts active lines clear of inline completion popups, smooths floating top-bar scroll attenuation, pins the Format tile's `Aa` symbol on Chinese locales, raises Rosé Pine Dawn muted/accent tokens to WCAG AA (`>= 4.5:1`) across Desktop and iOS, pixel-snaps bullet/ring/guide/heading/math baselines with Songti SC journal serif fallback, stabilizes the keyboard accessory bar and 375pt format labels, and adds recursive `<tspan>` layout plus adaptive dark-mode surfaces in the SVG renderer.
- **iOS sheets and toasts**: unifies `FlowieTheme` surfaces and `36pt` sheet styling across Sync Settings, Open-Source Notices, Share, Import/Export, Calendar, and Jump sheets, eliminates `LazyVGrid` ID collisions so leading blanks and days `1–6` always render in the calendar picker, makes 6-week calendars scrollable, opens Jump in large detent with opaque section headers and deduplicated page results, and refines `UndoToast` border/dark-mode appearance.
- **Desktop settings, overlays, and secondary pages**: keeps Settings width independent of outline content width and adds real bottom scroll padding, moves `← Back` to the leading side across Settings, Trash, and read-only What's New, fixes shortcut recording pills and duplicate context-menu IDs, adds a clear-color swatch in Format menu, scales the Calendar grid cleanly across UI sizes with distinct Today/journal states, places Eye-Care badges in theme preview corners so all card titles stay untruncated, and adds clean ellipsis truncation across Palette and Trash rows.
- **Desktop outline layout and typography**: renders zoomed page and journal titles with dedicated heading weight and click-to-edit date handling, aligns top bar, title, bullets, and backlinks to one horizontal axis, keeps multi-word and CJK inline code/link/tag pills continuous without overlap seams on `$…$` formula lines across both display and edit modes, frames responsive images without blank caption gaps, and aligns code/quote/numbered/query/backlink gutters and sidebar resize layering.
- **Desktop controls and truncation**: adapts `on_accent` contrast when switching accent colors, keeps unchecked checkboxes and dark-mode off-state toggle thumbs clearly visible, borders high-contrast settings cards, enforces concentric inner radii and ellipsis truncation across menus, fields, and pickers, and unifies Chinese UI quotes.
- **Zooming out**:
  - Jumping back across multiple levels via breadcrumbs or intermediate ancestors preserves earlier parent scroll positions.
  - Zooming out to an unvisited parent places the returned bullet (or its collapsed ancestor) near the upper third of the viewport without title-snap drift.
- **Large outlines**:
  - Scrolling upward after zooming out or jumping into a long outline pre-measures nearby rows so crossing wrapped paragraphs never jumps.
  - Background height refinement no longer wakes or shifts the scrollbar.

## [1.1.9] - 2026-12-06

Special thanks to [@zxhd863943427](https://github.com/zxhd863943427) for the detailed feedback, reproducible test corpora, and patient testing in [Discussion #34](https://github.com/wesleyel/flowie/discussions/34) that helped track down these edge cases and large-outline bottlenecks.

### Changed

- **Pasting code**: pasting a multiline snippet into a code bullet keeps it in that bullet, including indentation and blank lines. One undo restores the previous text.
- **Markdown code blocks**: a fenced block imports as one code bullet. Each plain code bullet exports as its own fenced block.
- **Opening large outlines**: the first screen appears while Flowie refines the heights of off-screen rows.
- **Outline search and quick jump**: on large outlines you can keep typing while Flowie searches. New input replaces the pending query.

### Fixed

- **Desktop windows**: a window closed while maximized reopens maximized, with its title-bar controls available.
- **Quick jump**: arrow keys stop at the ends of the results and keep the selected entry visible, including after resizing the window.
- **Large outlines**: expanding or collapsing all levels is faster on pages with thousands of sibling bullets.
- **Branch menus**: Expand all below and Collapse all below act on the selected branches. Other branches keep their fold state.
- **Scrolling**: a wheel or trackpad movement covers the same distance deep in a long outline as it does near the top.
- **Scrollbar**: the outline stays in place when you grab the thumb, and dragging to either end reaches the first or last row.
- **Back and Forward**: returning to a page restores the passage you were reading, even if the text selection is elsewhere. Typing resumes at that selection.
- **Zooming out**: returning to the parent keeps the bullet you just left visible, near its previous position on screen.

## [1.1.8] - 2026-12-04

### Added

- **Duplicate with ⌘D** (Ctrl+D on Windows and Linux): duplicates the selected bullets, or the one you are editing, right below themselves; it is also in the Outline menu.
- **Leave a note with Enter**: in a note, pressing Enter again on an empty last line removes that line and starts the next bullet, as Enter at the end of the bullet would.

### Changed

- **Inline markup only expands at the cursor**: while editing a bullet, markup characters (`**`, `*`, `~~`, `` ` ``, `==`, `{color}…{/}`, `\`) and web link addresses (`[label](url)`) stay folded away until the cursor or selection touches them (either edge included, so what Backspace or Delete removes next is always on screen), reducing line-wrap jumps when clicking into a bullet. Bullet links (`flowie:`) remain folded as before.
- **Trash shortcut (macOS)**: File → Trash is now ⌘⌥⌫ instead of ⌘⇧⌦, which laptop keyboards can't type without Fn. Windows and Linux keep Ctrl+Shift+Delete.
- **Math and mirror shortcuts (macOS)**: inline math is now ⌃⌘M and Mirror… is ⌘⌥⇧M, so ⌘M minimizes the window again (Window → Minimize shows it) and ⌘⌥M is left to macOS. Windows and Linux keep Ctrl+M and Alt+M.
- **Theme swatches**: each theme in Settings → Appearance now shows a dot split diagonally into its background and accent color, so light and dark themes with the same accent tell apart at a glance.
- **New built-in themes**: Catppuccin Latte, Gruvbox Light, Catppuccin Mocha and Tokyo Night join Flowie Light and Flowie Dark, plus a light and a dark High Contrast theme whose text meets WCAG AAA. Paper, Midnight and Black are gone; if you used one, Flowie switches to Flowie Light or Flowie Dark.
- **Shift-Enter is a line break**: Shift-Enter now starts a new line inside a bullet or its note, everywhere. Notes open and close with ⌥Enter (Alt+Enter on Windows and Linux). The path, links and the window title show a bullet's first line, and Markdown export keeps the extra lines inside the list item.
- **Agents attach images from a folder you choose**: the MCP `attach_image` tool now takes the `path` of an image file inside the folder set in Settings → Agent → Image folder instead of base64 bytes in `data`, and Flowie reads nothing outside it.

### Fixed

- **Typing `**`**: two stars typed before the closing pair were read as an empty italic and vanished from the bullet; they now stay as typed until the bold is closed.
- **Settings → About in the browser**: Data showed "In memory (not saved)" even though the outline is saved in the browser's storage (OPFS); it now names where the outline lives again.
- **"Copy Link" toast**: copying a bullet's link showed a literal `{count}` in the toast; it now reads normally.
- **Returning to a page**: going back or zooming out after zooming in by clicking a bullet, a breadcrumb or a link lost the page's scroll position and the bullet you were on; both come back now.

## [1.1.7] - 2026-12-03

### Added

- **Themes**: pick a light and a dark theme in Settings → Appearance. Flowie Light and Flowie Dark look as before; Paper, Midnight and Black are new, and you can make your own: **New Theme…** copies the current theme into `settings.json` with every color, radius and font written out, ready to edit (see the [UI framework guide](docs/dev/ui-framework.md)).
- **Fonts and text size**: choose the interface, outline and code fonts, and set the interface size (11–18 px) and outline size (12–24 px) separately. Headings, notes and code scale with the outline size.
- **Accent color "Theme"**: a new first choice keeps the theme's own accent color.

### Changed

- **Settings**: the sidebar groups the tabs into Options and Integrations and has a search box that finds the tab holding a setting; each tab lays its settings out as cards of rows, with the control beside each one. Themes, accent color and fonts are picked from dropdowns, on/off settings use switches, and About now holds the version, language, settings file and data folder, outline statistics and contact links.

### Fixed

- **Menu bar flashing (macOS)**: selecting text or editing no longer makes the menu bar flash and the Window menu disappear for a moment; the menus are rebuilt only when a menu or label changes, and checkmarks update in place.

## [1.1.6] - 2026-12-03

### Changed

- **Typing in large outlines is smoother**: typing a character now re-measures only the bullet you are editing instead of every bullet in the outline.

### Fixed

- **Undo/Redo crash (`Cmd+Z`)**: fixed a crash when undoing or redoing operations that remove or change the currently edited/selected/zoomed bullet, by applying history updates to the outline page immediately before syncing native menus and window state, and clamping restored caret offsets safely.
- **Shortcut macros**: a macro that opened What's New partway through no longer stops later edits from being saved until restart; undo and redo inside a macro step no longer mix its edits into an earlier step, and a macro that rolls back no longer leaves its removed bullets on screen.
- **Outline after outside changes**: when sync, an AI assistant, or undo removes or shortens the bullet you are on, the outline now drops a stale selection, slash menu, drag target or hover card and keeps the text cursor inside the text, instead of acting on bullets that are gone or crashing.
- **Move to / Mirror to a new page**: choosing a new page no longer leaves an empty page behind when nothing could be moved or mirrored, and moving a bullet that sync or an AI assistant deleted while the picker was open no longer crashes; the new page and the move undo together.
- **Large selections**: with thousands of bullets selected, keeping the menu bar's checkmarks (color, block type) up to date no longer costs several milliseconds on every frame.

## [1.1.5] - 2026-12-02

### Added

- **Page navigation and line-edge selection**: added `PageUp` / `PageDown` and `Shift+PageUp` / `Shift+PageDown` shortcuts across the outline, search, picker popups, settings, and auxiliary pages, and added `Shift+Home` / `Shift+End` (plus `Ctrl+Shift+A` / `Ctrl+Shift+E` on macOS) and visual-line `Home` / `End` navigation in wrapped/multiline text, block selection, and single-line fields.

### Changed

- **Full-page Settings & unified keybindings**: Settings now opens as a full navigation page integrated with Back/Forward history, shortcuts migrate cleanly to unified rule-based `bindings` supporting multi-keystroke sequences and layered contexts, and save errors offer an inline **Retry** action plus an unsaved-changes confirmation prompt on quit.
- **UI refactoring**: refactored desktop UI components and unified page and settings layouts.

### Fixed

- **What's New and Trash layout**: both pages now respect the **Content width** and **Line spacing** settings (including cycling content width with the keyboard shortcut while open).
- **Empty page editing & scroll to bottom**: clicking the blank area below the title on an empty zoomed page reliably starts a new child bullet, scrolling to the bottom reaches the end of the page, and browser hash navigation dismisses open overlays cleanly.

## [1.1.4] - 2026-12-02

### Added

- **SVG images**: `image` bullets now support `.svg` files (stored, sized, rendered, copied, and synced across devices).

### Changed

- **Image bullets**: inserting an image while editing a bullet converts that bullet into an image bullet with its existing text as the caption, and pressing Backspace at the start of an image caption removes the image and converts the bullet back into a normal bullet.

### Fixed

- **flowie-server CLI**: exit with status `0` and print usage to stdout when passed `-h` or `--help` (fixes the Docker PR smoke check).

## [1.1.3] - 2026-12-01

### Added

- **Line spacing**: added a **Line spacing** setting in Settings → Editor with **Normal**, **Wide**, and **Relaxed** options.

### Changed

- **Settings → Editor**: moved **Content width** from Appearance into the Editor tab, and replaced the wide segmented bar for **Enter in paragraph** with a compact toggle switch and live status label.
- **Shift+Enter to note**: pressing `Shift+Enter` in the middle of a bullet or paragraph now moves the text after the caret into the start of its note (stripping an adjacent line break in multiline paragraphs), instead of leaving it behind in the body.
- **iOS Customize Toolbar**: replaced toggle switches with a two-section drag-and-drop list (**Top-Right Toolbar** and **Always in … Menu**) so buttons can be prioritized by order or kept in the `…` menu, and distinguished active states with distinct icons for Reading Mode (`book` / `book.fill`), Star (`star` / `star.fill`), Hide Completed (`checklist` / `eye.slash`), and Two Panes (`rectangle.split.2x1` / `rectangle.split.2x1.fill`).

### Fixed

- **Inline math baseline**: aligned inline KaTeX formulas with surrounding text baselines (fixing the negative `FontMetrics::descent` sign mismatch on macOS, respecting block/note font sizes and line spacing, and padding deep formulas such as fractions).
- **iOS page toolbar**: capped visible top-right toolbar buttons in compact widths (`3` on top-level tabs, `1` on inline sub-pages) and truncated compact inline titles in `.principal` instead of letting long titles crush trailing items into a nested system overflow `…` menu, keeping unpinned/overflowed actions inside Flowie's own `…` menu and applying toolbar changes immediately without reopening the page.

## [1.1.2] - 2026-11-30

### Changed

- **Self-hosted sync (Docker / GHCR)**: publish prebuilt multi-architecture `flowie-server` images (`linux/amd64`, `linux/arm64`) to GitHub Container Registry and default `docker-compose.yml` to the GHCR image.
- **Documentation & website**: reorganized user and developer documentation and refreshed the README and website.

### Fixed

- **Browser IME (Chinese / CJK input)**: fixed a duplicate first Latin character before composition and positioned the IME candidate window at the active caret.
- **macOS packaging**: enabled Developer ID signing and Apple notarization in the release workflow.

## [1.1.1] - 2026-11-29

### Added

- **Self-hosted sync (Docker)**: added `Dockerfile`, `docker-compose.yml`, and `.dockerignore` to run `flowie-server` with persistent `/data` storage in one command (`docker compose up -d --build`).

### Changed

- **Paragraphs & Settings → Editor**: pressing Enter inside a paragraph now inserts a line break first, and pressing Enter a second time on the trailing empty line creates the next paragraph (empty paragraphs still turn back into bullets). Added a new **Editor** tab in Settings to switch between line break (double-Enter) and immediate split.
- **Content width**: the default content width in Settings → Appearance is now **Medium** instead of Full.
- **Browser app**: now renders Flowie's full desktop GPUI interface 1:1 on an HTML `<canvas>` (`gpui_web` via WebGPU/WebGL2) instead of a separate Preact/DOM rewrite, keeping OPFS local persistence (`sqlite-wasm-rs` `memvfs`), bundled fonts and LaTeX math, server sync (`FetchHttpClient`), and offline PWA support.

## [1.1.0] - 2026-11-29

### Added

- **Sync**: keep your outline the same across your computers through a Flowie server you run yourself (`flowie-server`, see `docs/sync.md`). Turn it on in Settings → Sync with the server's address and a device token. Each bullet and each of its fields sync on their own (images, stars and saved searches included), so edits made on different devices at once, or offline, all come through; the row you are typing in takes what changed elsewhere when you leave it. When two devices change the same text at the same time, the version that loses is kept under Settings → Sync → Conflict copies, to restore as a bullet or dismiss. To take the server's outline instead of merging this device's into it, use Start over from the server in the same tab; the replaced outline is kept beside the database. Before the first sync with a server, Flowie keeps a copy of the database beside it, and a new device joining an outline doesn't add its untouched tutorial to it. An icon in the top bar shows whether sync is up to date, syncing or offline.
- **iCloud sync (Mac App Store version)**: choose iCloud in Settings → Sync to keep your outline in step across your Macs, iPhone and iPad through your iCloud account's private database with nothing to set up (macOS 14 or later on the Mac). Images sync once before the bullets that show them; signing out of iCloud stops sync and keeps the outline on the device. Versions not from the Mac App Store report iCloud unavailable and can sync with your own server.
- **Browser app (preview)**: hosted at `https://wesleyel.github.io/flowie/app/` and deployable on any HTTPS static site as well as `flowie-server serve --web web/dist`. Runs the same Rust core compiled to WebAssembly over local OPFS storage, with optional server sync (including cross-origin sync to `flowie-server`), appearance and language settings, rich-text and LaTeX math rendering, keyboard editing and `/` block types, saved searches, calendar and journal navigation, Recently Deleted with restore, import and export of Markdown, plain text, OPML and `.flowie` packages (⌘⇧I / ⌘⇧E), pasted/dropped/`/image` images stored locally and synced, a command menu, rebindable shortcuts (Settings → Shortcuts), Settings → About with open-source notices, the tutorial outline, and PWA installation with offline updates.
- **System tray (Windows & Linux)**: closing the window can now hide Flowie to the system tray so it stays running in the background (including MCP access) and reopens from the tray icon or menu. Settings → General lets you choose between Ask, Hide to tray, and Quit, with automatic fallback to quitting on desktops without a system tray host.

### Changed

- **Settings → Sync**: a single status box under Off / iCloud / My own server shows whether sync is up to date (with last-synced time), syncing, offline with the reason, or unavailable, matching the cloud icon in the top bar.
- **Browser app**: long pages virtualize rows so only bullets near the window are drawn, sync changes appear live while typing in another bullet, and the layout adapts across desktop and mobile widths with persistent offline storage when supported.
- **Markdown export**: code rows are exported (and copied) as fenced code blocks so re-importing Markdown preserves them, and plain-text export keeps code verbatim.
- **Database**: upgrades to format 6 (recording per-field timestamps and move origins for sync) with an automatic `flowie.sqlite.backup-v5-<timestamp>` backup before upgrading. Flowie 1.0.x cannot open format 6 databases.

### Fixed

- **Linux AppImage**: bundles `libxkbcommon`, `libxkbcommon-x11` and `libxcb-xkb`, so the AppImage starts on light X11 desktops (i3, Openbox, XFCE) where those libraries aren't installed.
- **Linux alerts**: confirmation dialogs such as deleting from the Trash forever use Flowie's own themed sheet and wrap long explanations instead of cutting them off.
- **Markdown import**: fenced code blocks (```` ``` ```` and `~~~`) import line by line as code rows without turning `#` comments or `-` lines into headings or list items, and prose articles without list markers import paragraphs as paragraph rows.
- **Scrolling**: editing text to the same length, changing an image, zooming between pages, or folding deeply nested rows keeps the scrollbar height map aligned without rescanning every row twice.

## [1.1.0-rc.2] - 2026-11-28

### Fixed

- **iCloud sync (Mac App Store version)**: the build now names CloudKit's production environment, which App Store Connect requires before it accepts a build that syncs through iCloud.

## [1.1.0-rc.1] - 2026-11-28

### Added

- **System tray (Windows & Linux)**: closing the window can now hide Flowie to the system tray so it stays running in the background (including MCP access) and reopens from the tray icon or menu. By default, closing asks whether to hide to the tray or quit (with a “Remember my choice” checkbox), and Settings → General lets you switch between Ask, Hide to tray, and Quit. On desktops without a system tray host (such as GNOME without an AppIndicator extension), closing falls back to quitting automatically.
- **Sync**: keep your outline the same on your computers through a Flowie server you run yourself (`flowie-server`, see docs/sync.md). Turn it on in Settings → Sync with the server's address and a device token. Each bullet and each of its fields sync on their own (images, stars and saved searches included), so edits made on different devices at once, or offline, all come through; the row you are typing in takes what changed elsewhere when you leave it. When two devices change the same text at the same time, the version that loses is kept under Settings → Sync → Conflict copies, to restore as a bullet or dismiss. To take the server’s outline instead of merging this device’s into it, use Start over from the server in the same tab; the replaced outline is kept beside the database. Before the first sync with a server, Flowie keeps a copy of the database beside it, and a new device joining an outline doesn't add its untouched tutorial to it. A server this outline didn't sync with last gets all of it, bullets written before sync was turned on included. An icon in the top bar shows whether sync is up to date, syncing or offline.

- **iCloud sync (Mac App Store version)**: choose iCloud in Settings → Sync to keep the outline the same on your Macs and, with the coming iPhone app, your iPhone, through your iCloud account's private database with nothing to set up. It syncs bullet by bullet like a server does (conflict copies and the snapshot before the first sync included); signing out of iCloud stops it and keeps the outline here. Versions not from the Mac App Store say iCloud is unavailable in that build and can sync with your own server. Images sync too: each image file is stored in iCloud once, before the bullets that show it. Needs macOS 14 or later.

- **Browser (preview)**: `flowie-server serve --web web` also serves a browser version that syncs with it: open the server's address, paste a device token, and work with the outline: open any bullet as a page, fold, add, edit, tick off and delete bullets, with Enter, Tab and Shift-Tab as on the desktop; search with the desktop's filters, star pages, open today's journal page, see images, and undo with ⌘Z or Ctrl+Z. It keeps the outline in the browser's storage and its own files in a service worker, so it opens offline too and can be installed as an app, and runs the same core as the desktop app, compiled to WebAssembly.

### Changed

- **Settings → Sync**: the page is laid out more simply: under the choice of Off, iCloud or your own server, one box shows where sync stands (up to date with the time of the last sync, syncing, can’t sync with the reason, or iCloud unavailable), and the server fields only show when your own server is chosen. The top bar’s cloud uses the same states: a check when up to date, red with an alert when sync fails, and it also shows when sync is on but not yet connected.
- **Markdown export**: code rows are exported (and copied) as fenced code blocks, so they come back as code when the Markdown is imported again, and plain-text export keeps code exactly as written.
- **Database**: the outline's database moves to a new format that records what syncing bullets between devices will need: when each field of a bullet was last changed, the bullet a moved one came from, and room for fields written by newer versions. Opening an outline upgrades it once and keeps a backup beside it (`flowie.sqlite.backup-v5-<timestamp>`). Flowie 1.0.x can't open the upgraded database.

### Fixed

- **Markdown import**: fenced code blocks (```` ``` ```` and `~~~`) now import line by line as code rows without turning `#` comments or `-` lines into headings or list items, and articles with headings and paragraphs (and no list markers) now import prose as joined paragraph rows instead of bullets.
- **Scrolling**: editing text to the same length, changing an image, zooming between pages, or folding deeply nested rows no longer leaves the scrollbar height map out of sync, and large zoom or search switches no longer scan every row twice.

## [1.0.1] - 2026-11-26

**Upgrading from a release candidate?** Export your outline as OPML or as a `.flowie` share package before updating, then import it into 1.0.1: a database from a candidate is kept aside as `flowie.sqlite.old-<timestamp>`, not upgraded. From 1.0.0 on, updates upgrade the database in place after backing it up.

### Added

- **Shortcuts**: Settings → Shortcuts has a search box that finds a shortcut by its name (in English too), or by its keys as shown (⌘B) or typed (cmd-b).
- **Scrolling**: ⌘⌥↓ scrolls to the end of the page and ⌘⌥↑ back to the top (Ctrl+End and Ctrl+Home on Windows and Linux), also in the Outline menu.
- **Content width**: limit how wide the outline's text grows in a wide or full-screen window, for easier reading: narrow, medium or full width, in Settings → Appearance or with ⌃⌘W (Alt+W on Windows and Linux), which switches between them. The page title and rows sit in a centered column; full width, as before, is the default.
- **Slash menu**: `、` at the start of a word opens the slash menu too. Chinese input methods type it for the / key, so you no longer have to switch to English input first.

### Changed

- **Settings**: the Appearance tab groups its settings, with a line between groups: the theme and accent color with their preview right under them, then content width, then language.
- **Scrolling**: rows fade out as they scroll under the top bar instead of being cut off at its edge.

### Fixed

- **Folding**: expanding or collapsing a bullet with its arrow keeps the page where it is. It used to scroll to the bullet being edited when that was below, so expanding a long subtree above it jumped to the bottom.
- **Performance**: folding or unfolding a bullet with many rows under it (or expanding everything) no longer stutters. Past about 150 rows, they appear or go at once instead of each growing or shrinking in.
- **Scrolling**: in a long outline the scrollbar has the right size from the start and no longer jumps as you scroll, and dragging it takes you where it points, to the end of the page in one go. Rows not drawn yet used to count as having no height; Flowie now works out each row's height from its text (measuring each character's width once and breaking lines the way the row does), and the heights of drawn rows replace those.
- **Markdown import**: headings now give the imported outline its structure: everything under a heading, down to the next heading of the same or a higher level, goes under it. `####` to `######` headings import as level-3 headings instead of rows that start with hashes, and a paragraph separated by a blank line becomes a paragraph row of its own instead of being added to the note of the item above, so a long article no longer ends up in one huge note.
- **Memory**: undo history takes far less memory. An undo step now keeps one copy of each bullet as it was before the step, instead of copies from before and after every change; importing Moby-Dick five times used to add about 13 MB for undo and now adds under 1 MB.
- **Trash**: deleting bullets forever, or emptying the Trash, gives the space back: the database file shrinks once enough of it is free, instead of keeping its size.
- **Editing**: pressing Enter on the last row in the window scrolls the new row into view instead of leaving it just below the edge.
- **Paragraphs**: Enter on a paragraph starts another paragraph instead of a bullet, like to-dos and numbered items; Enter on an empty paragraph turns it into a bullet.
- **Code blocks**: pasting several lines of text into a code row no longer reads them as an outline. Each line becomes a code row of its own, exactly as written, so `#` comments, `-` and indentation stay code.
- **Search**: with a search filter on, copying bullets copies only the rows the filter shows, as they appear. Cut still takes whole bullets, since it moves them, and deleting a bullet whose children the filter hides now says how many hidden bullets went to the Trash with it.

## [1.0.0] - 2026-11-26

**Upgrading from a release candidate?** Export your outline as OPML or as a `.flowie` share package before updating, then import it into 1.0. Flowie preserves the old database as `flowie.sqlite.old-<timestamp>` and keeps its images beside it. Do not rename the old database over the new one.

### Added

- **Linux**: the window has a title bar on every desktop. Flowie asks the window manager to draw one, and on GNOME under Wayland, which doesn't, the menu bar becomes the title bar: drag it to move the window, double-click it to maximize, right-click it for the window menu. It carries the window buttons in the desktop's layout, and the window gets a border, a shadow and resize edges. `FLOWIE_X11=1` runs Flowie through X11 (XWayland) instead.
- **Linux**: releases include a preview build for x86_64: an AppImage, and a tar.gz to extract into `~/.local`. Both bring a desktop entry, icons and the `.flowie` file type, and the AppImage's own path is what Settings → Agent gives MCP clients.

### Changed

- **Platform support**: macOS is the primary release; Windows x64 and Linux x86_64 are available as previews.
- **Journal**: the Journal and each day's page now have fixed IDs instead of being found by their text. Imported copies of older journal pages remain ordinary outline pages; Today and the calendar use the new journal.
- **Linux**: the socket that `flowie mcp` and a second launch use to reach the running app is now in your runtime folder (`$XDG_RUNTIME_DIR`, usually `/run/user/<uid>`) rather than in `/tmp`.
- **Storage**: a bullet's position among its siblings is now a short text key that a new bullet or a move can always fit between, so inserting or moving a bullet changes only that bullet and never renumbers its siblings. This changes the database format: a database from an earlier release candidate is kept beside the new one as `<database>.old-<timestamp>` and Flowie starts with an empty outline.
- **Storage**: a star is now saved on its bullet, with its place in the starred list, instead of in one shared list, so two devices can star bullets at the same time once sync arrives. Saved searches are kept apart from this device's own state (window, scroll, open page), as preferences that will sync. Starring is still not an undo step, and undo no longer touches stars.
- **Trash**: a deleted bullet now stays in the outline's data, marked as deleted, instead of being copied into a separate Trash list, so deleting and restoring can sync once sync arrives. The Trash page lists and restores entries as before. A few things differ: **Delete forever** asks first and is final, and undo no longer brings back what it removed; a bullet deleted inside one you deleted later is part of that entry and gets its own entry once the outer one is restored; entries older than 30 days are also cleared at launch; and opening a journal day whose page is in the Trash brings the page back with what you wrote instead of starting an empty one.
- **Storage**: 1.0 establishes database format 5. Future updates can migrate 1.0 and later databases in place after making a backup as `<database>.backup-v<format>-<timestamp>`. Flowie keeps the three newest backups; if the copy or upgrade fails, the database is left untouched.

### Fixed

- **Windows**: PR test builds now embed the DirectX shaders instead of looking for them on the CI machine. Windows test and release packages link the Visual C++ runtime statically so it doesn't have to be installed separately.
- **Storage**: a database saved by a newer Flowie, or one that can't be opened, no longer opens silently as an empty outline: the window stays empty, without the tutorial, a banner says what happened and that nothing in the window is saved, and the database file is left untouched.
- **Files**: when the file dialog can't open, importing, exporting and inserting images say so instead of doing nothing. On Linux this happens without xdg-desktop-portal, and the message says what to install.

## [1.0.0-rc.6] - 2026-11-25

### Added

- **Tutorial**: rewritten in three parts: a short Getting started, three examples to adapt (a project, a to-do list and reading notes), and a Manual with every feature, its lessons collapsed. The Images lesson shows an example image.
- **Pages**: the page title now scrolls with the page and collapses into the top bar. The path there then switches from the page's parents to a Home icon followed by the page and the parents of the topmost visible bullet, and the page's reference count moves next to the star. A title left half collapsed snaps open or shut when you stop scrolling.
- **MCP**: add the `batch` tool, which applies many `create`, `journal`, `update`, `complete`, `move` and `delete` operations in one call, all or nothing and as a single undo step. A `create` can carry a `key` so later operations in the batch can refer to the bullet it created.
- **MCP**: `read` and `move` accept `ids` to read several subtrees, or move several bullets in order, in one call.
- **macOS**: add a Window menu with Minimize, Zoom and Bring All to Front. macOS adds its own window items to it, including Fill, Center, Move & Resize, and moving the window to another display or an iPad.

### Changed

- **Search**: the search box rests as a search icon in the top bar and widens into the full box when you click it or press Find; it narrows back once you leave it empty.
- **Pages**: the top bar's path lines up with the page title and uses the same text color as the page.
- **macOS**: What's New is now only in the Help menu, not in the Flowie menu.

### Fixed

- **MCP**: a write that fails partway no longer leaves part of its changes behind, such as a journal page created for a `journal` call whose Markdown was invalid.

## [1.0.0-rc.5] - 2026-11-24

### Added

- **MCP**: add the `current` tool to report the active page, search filter, and focused or selected bullets, and accept `"current"` as a node ID.
- **MCP**: automatically focus bullets edited by an agent (jumping to their page, expanding collapsed ancestors and scrolling them into view), configurable under **Settings → Agent**.

### Fixed

- **Storage**: keep pending changes and retry after a database write fails. Flowie shows a save warning and asks for confirmation if you try to quit or close the window while changes still can't be saved.
- **Editing**: Backspace at the start of a bullet preserves its note when merging and leaves bullets with images or mirror links in place.
- **Images**: startup cleanup preserves old image files that are reused when you paste the same image again.
- **Trash**: entries with damaged or empty data are marked as unrestorable instead of showing a Restore button that does nothing.
- **Trash**: undoing a restore puts the bullets back in Trash instead of losing them. Delete Forever removes every entry for that bullet.
- **MCP**: `complete` on Home returns an error instead of crashing Flowie.
- **MCP**: `delete` checks every ID before deleting anything, so one bad ID no longer leaves earlier deletions half-applied.
- **MCP**: `create` removes the parent's only child as a blank placeholder only if it is an empty plain bullet. Images, mirrors and bullets with a note are kept.
- **MCP**: `read` and `open` with `today` or a date no longer create journal pages. They return an error when the page does not exist, so read-only mode never changes the outline.

## [1.0.0-rc.4] - 2026-11-24

### Breaking changes

- **MCP**: node IDs are now UUID strings or short hexadecimal prefixes; clients sending numeric IDs must update their requests.
- **Storage**: Flowie uses UUIDs for bullets. If the app opens an older database, it keeps the old file beside the new database as `<database>.old-<timestamp>`. Database initialization stops if moving the old file fails.

### Upgrade a database from RC3 to RC4

Quit Flowie and run the one-time migration tool before opening your RC3 database in RC4. The tool supports only `1.0.0-rc.3` → `1.0.0-rc.4` and is available only as an attachment to this release.

- **macOS (Apple silicon and Intel)** — unzip the tool, open Terminal in the extracted folder and run `./migrate-rc3-to-rc4 --replace "$HOME/Library/Application Support/Flowie/flowie.sqlite"`. [Download the macOS tool](https://github.com/wesleyel/flowie/releases/download/v1.0.0-rc.4/Flowie-1.0.0-rc.4-migration-macos.zip).
- **Windows (64-bit)** — unzip the tool, open PowerShell in the extracted folder and run `.\migrate-rc3-to-rc4.exe --replace "$env:LOCALAPPDATA\Flowie\flowie.sqlite"`. [Download the Windows tool](https://github.com/wesleyel/flowie/releases/download/v1.0.0-rc.4/Flowie-1.0.0-rc.4-migration-windows-x64.zip).
- If Flowie uses a different database, substitute its path. With `--replace`, the tool saves a backup next to it as `<database>.rc3-backup-<timestamp>`, including committed WAL changes. Keep the backup until you check your outline in RC4. To make a migrated copy instead, run the tool with the old and new database paths as its two arguments, without `--replace`.
- You can also export OPML from Home with nothing selected in the old app, then import it at Home in the new app. OPML from RC3 and earlier keeps text, order, hierarchy, notes, completion and block types. Recreate internal links and mirrors after importing. Stars, saved searches, Trash, fold state and image files are left out.

### Added

- **OPML**: preserve bullet IDs, mirrors and internal links in new exports. Readers that only use the standard `text` attribute display the mirror's source text. Importing again creates an independent copy, with links and mirrors pointing to the corresponding copied bullets.
- **Settings**: add author name and author ID in General, and a device ID per outline database.
- **Sharing**: add Export as Package to save bullets and descendants as a `.flowie` file, with an option to leave completed bullets out.
- **Sharing**: open `.flowie` packages for preview and import into a chosen location; imported bullets keep their IDs, and importing again creates a copy.
- **Sharing**: mark imported package bullets unread and find them with `is:new`.
- **Sharing**: offer to update an imported package while preserving local changes; copied imports retain their update mapping.
- **Images**: attach one image to each bullet by pasting, dropping files or using Insert Image.
- **Images**: transfer image files with a `.flowie` share package or with Markdown and its accompanying `images` folder. OPML carries only the image type and caption.
- **What's New**: browse release notes as nested bullets. Edits last until the page closes. The page can open after an update and marks new versions.

### Changed

- **Identity**: give bullets random UUIDs and show short IDs over MCP.
- **Links**: list backlinks and mirrors in outline order.
- **Editing**: show internal links by label and move or delete the caret over a whole link.
- **Links**: preview a linked bullet's path, text, note and first children on hover.

### Fixed

- **OPML**: when duplicate IDs make a link or mirror ambiguous, import its text rather than pointing it at the wrong bullet.
- **Editing**: moving the caret between bullets keeps its visible column even when a link hides its destination.
- **Navigation**: closing Trash or What's New restores the previous outline selection; outline commands no longer act on the hidden page.
- **Images**: concurrent writes of the same attachment use separate temporary files.
- **Images**: store attachments in a separate folder per database so cleaning up one outline preserves the others' images.
- **Dependencies**: update `url` to 2.5.9 for the stack overflow in deeply nested `blob:` URLs reported as RUSTSEC-2026-0592.
- **Search**: restore the previous scroll position when clearing a search.

## [1.0.0-rc.3] - 2026-11-22

### Added

- **Formatting**: add text color shortcuts, ⌘⌃1 through ⌘⌃7 for red, orange, yellow, green, blue, purple and gray, ⌘⌃0 to clear and ⌘⌃C to cycle.
- **Window**: restore size, position, display and full-screen state when reopening, adjusting the window if its display is gone.
- **Platforms**: add Windows 10 and 11 (64-bit) release archives and support building Linux from source.
- **Window**: focus an existing Flowie window on a second launch, and keep MCP-started windows from taking focus.

### Changed

- **Shortcuts**: show configured shortcuts in hints, toasts and the tutorial using system notation.
- **Agents**: include `FLOWIE_DB` in MCP client configuration when using a non-default database.
- **Scrolling**: animate mouse-wheel scrolling smoothly.
- **Appearance**: improve the contrast between orange and yellow text in the light theme.
- **Releases**: publish GitHub release candidates as the latest version and offer them in the Homebrew cask.
- **Lists**: Enter continues a to-do or numbered list, while Enter on an empty item returns it to a plain bullet.

### Fixed

- **Navigation**: restore a bullet's previous scroll position when reopening it, including after restarting Flowie.

## [1.0.0-rc.2] - 2026-11-19

### Added

- **Releases**: include a universal macOS 13+ build archive with each GitHub release.
- **Installation**: add the Homebrew cask `brew install --cask wesleyel/tap/flowie`.
- **Outline**: add a bullet context menu for opening, folding, completing, starring, moving, mirroring, exporting and deleting bullets.
- **Scrolling**: add macOS overlay scrollbars to the outline, Trash, Settings, popovers, palette and menus.
- **Editing**: add Cut, Copy and Paste to the text context menu.

### Changed

- **Appearance**: update system and accent colors, menus, popovers, buttons, checkboxes, search field and toasts.
- **Dependencies**: use the current Zed GPUI snapshot through gpui-kit and skip unrecognized shortcut settings.

### Fixed

- **Editing**: support macOS Emacs-style editing shortcuts and allow changing them in Settings.
- **Editing**: snap mouse text selection to character boundaries.

## [1.0.0-rc.1] - 2026-11-18

Flowie 1.0.0's first release candidate, free software under GPL-3.0-or-later. The 1.0.0 release will also be available on the [Mac App Store](https://apps.apple.com/app/id6835913837).

### Added

- **Outlining**: zoom into each bullet as a page, with indentation, folding, moving, dragging and multi-selection.
- **Formatting**: add headings, to-dos, numbered lists, quotes, code blocks, plain text, bold, italic, strikethrough, highlights, text colors and links.
- **Math**: render inline `$…$` and display `$$…$$` LaTeX formulas natively with a live preview.
- **Links**: add internal links, backlinks and mirrors.
- **Tags**: add autocomplete for `#tags` and `@mentions`, plus clickable dates.
- **Journal**: create a page for each day and browse days in a calendar.
- **Search**: quickly open bullets, starred pages and saved searches, and filter by phrase, tag, person, to-do state, heading, note, date and recent changes.
- **Storage**: keep data in a local SQLite database without an account or cloud service.
- **Import and export**: support OPML, Markdown and text, including Workflowy exports, and keep deleted bullets in Trash for 30 days.
- **Shortcuts**: make every action customizable and include a built-in tutorial.
- **Appearance**: add light and dark themes, accent colors, English and Simplified Chinese.
- **Agents**: include an MCP server for assistants to read the outline and, when allowed in Settings, edit it.
- **Help**: add Send Feedback, the tutorial, Privacy Policy and Terms of Use.

### Security

- **Dependencies**: bundle SQLite 3.54.1 through rusqlite 0.43 to fix CVE-2026-119375.

[Unreleased]: https://github.com/wesleyel/flowie/compare/v1.2.2...HEAD
[1.2.2]: https://github.com/wesleyel/flowie/compare/v1.2.1...v1.2.2
[1.2.1]: https://github.com/wesleyel/flowie/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/wesleyel/flowie/compare/v1.2.0-rc.1...v1.2.0
[1.2.0-rc.1]: https://github.com/wesleyel/flowie/compare/v1.1.9...v1.2.0-rc.1
[1.1.9]: https://github.com/wesleyel/flowie/compare/v1.1.8...v1.1.9
[1.1.8]: https://github.com/wesleyel/flowie/compare/v1.1.7...v1.1.8
[1.1.7]: https://github.com/wesleyel/flowie/compare/v1.1.6...v1.1.7
[1.1.6]: https://github.com/wesleyel/flowie/compare/v1.1.5...v1.1.6
[1.1.5]: https://github.com/wesleyel/flowie/compare/v1.1.4...v1.1.5
[1.1.4]: https://github.com/wesleyel/flowie/compare/v1.1.3...v1.1.4
[1.1.3]: https://github.com/wesleyel/flowie/compare/v1.1.2...v1.1.3
[1.1.2]: https://github.com/wesleyel/flowie/compare/v1.1.1...v1.1.2
[1.1.1]: https://github.com/wesleyel/flowie/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/wesleyel/flowie/compare/v1.1.0-rc.2...v1.1.0
[1.1.0-rc.2]: https://github.com/wesleyel/flowie/compare/v1.1.0-rc.1...v1.1.0-rc.2
[1.1.0-rc.1]: https://github.com/wesleyel/flowie/compare/v1.0.1...v1.1.0-rc.1
[1.0.1]: https://github.com/wesleyel/flowie/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.6...v1.0.0
[1.0.0-rc.6]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.5...v1.0.0-rc.6
[1.0.0-rc.5]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.4...v1.0.0-rc.5
[1.0.0-rc.4]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.3...v1.0.0-rc.4
[1.0.0-rc.3]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.2...v1.0.0-rc.3
[1.0.0-rc.2]: https://github.com/wesleyel/flowie/compare/v1.0.0-rc.1...v1.0.0-rc.2
[1.0.0-rc.1]: https://github.com/wesleyel/flowie/releases/tag/v1.0.0-rc.1
