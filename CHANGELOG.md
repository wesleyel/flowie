# Changelog

All notable changes to Flowie are documented in this file.

Each version's section becomes its [GitHub release](https://github.com/wesleyel/flowie/releases)
notes (`cargo xtask check-notes`). Release candidates (`X.Y.Z-rc.N`) are GitHub
prereleases. Each release candidate lists only what changed since the previous
candidate; the final release summarizes all changes from its candidates. The `flowie` Homebrew cask follows Stable; `flowie@rc` follows the newest Stable or candidate.

## [Unreleased]

### Changed

- **iOS**
  - **Native Liquid Glass navigation** — the Today, Up and Jump controls use iOS’s native interactive selector. Hold and slide between them; the top title menu offers the calendar and ancestor pages. Quick Capture stays separate.

## [1.3.1-rc.1] - 2027-01-02

### Added

- **Editor**
  - **On startup** in File lets you resume where you left off or open Home, today’s journal or a chosen page.
  - **New Page** is available in File and beside Outline. Start writing from the first tutorial screen or follow the indentation hints on an empty bullet.
- **Formula fonts**
  - **Choose your formula font** in Settings → Appearance. KaTeX Classic stays the default; the bundled, openly licensed STIX Two Math is an experimental alternative. Native Windows also offers the installed Cambria Math face when it can be validated on that device. Cambria is not included with Flowie.
  - **Safe fallback**: unsupported formulas or unavailable fonts render wholly with KaTeX Classic, without changing your source text or saved choice. The choice is local to this device. Apple and the browser do not use the Windows-only Cambria face.

### Changed

- **UI**
  - **List controls** are easier to click beside the dot or checkbox.
  - **Browser** resumes the last saved page when opened without a link and offers retry and desktop-download options if startup fails.
  - **Code font choices** are limited to verified fixed-width families; existing settings remain available and indicate when a font cannot be verified.
- **Updates**
  - **Stable, RC and Nightly channels** are explicit in Settings → About. RC gets the newest official and candidate releases; Stable includes patch fixes. Returning to Stable from an RC never downgrades. Homebrew installations update through their own cask (`flowie` for Stable or `flowie@rc` for RC).
  - **Nightly** has an isolated experimental build feed; public Nightly builds are not available yet. Switching to or from Nightly requires a compatible manual installation.
- **Distribution**
  - The desktop release and validation pipelines now share testable DevOps scripts and independently verify Stable/RC distribution assets, checksums and provenance. Package-manager checks and manifest dry runs cover macOS, Windows and Linux; this does not yet publish to additional package repositories.
- **Dependencies**
  - Updated Tokio, flate2, Vite and the installation action used by CI.

### Fixed

- **Editor**
  - **Home and End** stay on the current line when navigating multiline text with folded formatting and formulas.
  - **Clearer thin math rules** in fractions and overlines at small text sizes, without shifting the surrounding text.

### Security

- Updated the zbus and variant dependencies to address RustSec advisories RUSTSEC-2026-0740, RUSTSEC-2026-0741, RUSTSEC-2026-0751 and RUSTSEC-2026-0752.

## [1.3.0] - 2026-12-28

### Added

- **Outline**
  - **Resize outline text** with `⌘=`, `⌘-` and `⌘0` on macOS to enlarge, shrink or reset it. On Windows and Linux, use `Ctrl+=`, `Ctrl+-` and `Ctrl+0`, or hold Ctrl and turn the mouse wheel over the active outline. Bullets and checkboxes scale with the text. Menus and the sidebar stay the same size. See your current shortcuts in Settings → Appearance → Outline size.
  - **Track progress** on the first two levels of a page. Expanded bullets show completed to-dos and folded bullets show how many children they contain. Click the count to unfold them, or show one more or one fewer level across the page.
  - **Jump to the original** by clicking a mirror’s source path. You can also open a bullet from another app with a `flowie://node/` link.
- **Search**
  - **Nested tags** let you group related notes under tags like `#work/design`. Click `#work` to find the whole branch, or rename the branch in one go.
  - **Star a search** in Search & Jump to run it again from the sidebar. Results now show the matching line, even in long, multiline bullets.
- **Editor**
  - **Format a selection** from the floating bar, or press `⌘/` and then 1–7 to pick a color. Use `⌘⇧B` to highlight and `⌘⇧X` to strike through. On Windows and Linux, use Ctrl in place of ⌘.
- **Agent**
  - **Connect an HTTP client** and set your own instructions in Settings → Agent. Assistants can read images, add pictures and edit several parts of the outline in a single undoable step.
- **Windows**
  - **Install without administrator access** to open Flowie from Start and import `.flowie` packages by double-clicking. A portable download is still available.

### Changed

- **Editor**
  - **Edit in place** as formatting marks appear around the text you’re editing and tuck away when you leave. Type LaTeX directly in a bullet to see a preview and spot errors below it.
  - **Edit a link** by clicking its text. Press F2 to change the address, or ⌘-click (Ctrl-click on Windows and Linux) to open it. Edit one tag or @name in place, use F2 to rename it everywhere, or click a date to pick a day from the calendar.
  - **Markdown** now recognizes `__bold__`, link titles, formatting inside links and addresses with parentheses. Comparisons such as `a == b && c == d` stay as typed.
- **Appearance**
  - **Paper themes** bring new colors, fonts and a sidebar with Search & Jump at the top. Hide the landscape in Settings → Appearance or switch between light and dark with `⌘⇧L` (`Ctrl+Shift+L` on Windows and Linux).
- **Agent**
  - **MCP clients need a refresh** after upgrading. The tool list now has six entries. Refresh it and update saved prompts to use `read` for searches and favorites and `write` for grouped edits.
- **macOS**
  - **Separate disk images** are available for Apple silicon and Intel Macs. In-app updates select the right download for your Mac.
- **iOS preview**
  - **Inline editing** brings the desktop’s formatting marks, formula previews and link editing to touch. Fold counts, to-do progress and Paper colors carry over too.

### Fixed

- **Editor**
  - **Completion menus** for `/`, `#` and `@` reopen when you backspace from a typo to a matching query.
  - **Chinese input** handles canceled composition and punctuation around links, tags and dates more reliably. Delayed pastes no longer replace newer edits.
- **Outline**
  - **Scrolling and selection** stay steadier on long pages with formulas and Chinese text. Indenting multiple rows keeps them selected, and moving branches with mirrors preserves to-do counts.
  - **Deleting a mirror** on iOS or in the browser keeps the original bullet and its children intact.
- **Sync**
  - **Large syncs** keep the window responsive and leave your reading position in place as remote edits arrive.
- **macOS**
  - **Quit with ⌘Q** from either the main window or Quick Capture. Flowie still prompts you if it cannot save.

## [1.3.0-rc.2] - 2026-12-28

### Changed

- **Editor**
  - **Symbols show where you are typing**: Move the cursor into bold, italic, strikethrough, highlighted, code or colored text and its symbols appear, so you can see and delete exactly what is there. They tuck away when you leave. Web addresses stay hidden. Backspace on a color symbol takes the color off.
  - **Write formulas in the text**: Click a formula or move into it to edit its LaTeX right in the bullet, with the result floating just below. A display formula shows its result under the source. Mistakes are underlined in red, and the reason appears once you pause. Enter starts a new line inside a formula, Tab jumps between brackets, and Esc hides the result.
  - **Links are plain text**: Click a link while editing and the cursor lands in its words, ready to type. One slim row below shows the address, with buttons to open, copy or remove the link, and disappears as you type. Click the address or press F2 to change it, and ⌘-click (Ctrl-click on Windows and Linux) to open the link.
  - **Edit tags and @names in place**: Click into one and type to change only that one. Press F2, or choose Rename everywhere from the right-click menu, to change them all; the row says how many. @names can now be renamed everywhere too.
  - **Dates open a calendar**: Pick a day and it is done, with nothing to confirm. After F2, choose a day with the arrow keys and press Return.
  - **Right-click menus**: Right-click a link, tag, date, highlight, code, formula or picture to see what you can do with it.

- **Markdown**
  - **Comparisons are no longer highlights**: `a == b && c == d` stays as typed; `==` highlights only when text follows it directly. Bold, italic and highlight also work when the selection includes a space at either end.
  - **`__bold__` is bold**: It works just like `**bold**`, so notes pasted from other apps no longer turn italic with stray underscores.
  - **Addresses with parentheses work**: Links such as `https://en.wikipedia.org/wiki/Rust_(programming_language)` are recognized and open in full.
  - **Links with a title**: `[text](address "title")` is a link too, and changing the address keeps the title.
  - **Backslashes before any symbol**: `1\.`, `\-`, `\(` and the like hide the backslash and show just the symbol.
  - **Formatting inside links**: Bold, italic, highlight and color in `[**text**](address)` show on the link.

- **Chinese text**
  - **Links, dates and tags beside Chinese**: Web addresses and dates are recognized right after Chinese characters, and tags and @names right after Chinese punctuation. An address followed by a Chinese full stop, comma or bracket no longer swallows the rest of the sentence.

- **iOS**
  - **Edit the way the desktop does**: Symbols appear when the cursor enters bold, colored text or a formula and tuck away when it leaves. Tap a formula to edit it right in the bullet with its result floating below, and mistakes marked and explained. Text no longer shifts or rewraps when you start editing.
  - **Tap a link, tag or date to change it**: While editing, tapping a link or date brings up one slim row below to open it, change its address, pick another day or remove the link, without leaving the text. Edit a tag in place, or choose Rename Everywhere from the edit menu, which first says how many places will change.

### Fixed

- **Performance**
  - **Faster formula editing**: In long outlines, editing a display formula starts more quickly and its preview appears sooner.

- **Outline**
  - **Accurate to-do progress**: The number of finished to-dos beside a bullet no longer comes up short after you move bullets that contain a mirror of their own parent.

## [1.3.0-rc.1] - 2026-12-27

### Added

- **Outline**
  - **Progress at a glance**: An open bullet in the first two levels of a page shows how many of the to-dos below it are done, with a thin progress bar when there is room.
  - **What a fold hides**: A collapsed bullet shows how many children it holds. Click the number to open it.
  - **Open a bullet by link**: In a desktop app that supports `flowie://node/` links, open a bullet by its full 32-digit hex ID. Add `?expand=all` to show the whole branch or `?expand=none` to see only direct children. Omit the option or use `?expand=keep` to use saved folds. Opening a link never changes those folds.
  - **Mirror source paths**: Click the path on the right of a mirror to return to the original bullet, or choose Go to mirror source in the command palette. Hover to see the full path.
  - **Fold controls**: Hover over a row with children to reveal a circled arrow for expanding or collapsing it. Indent guides stay continuous when the arrow is hidden.
  - **One level at a time**: In Outline or the command palette, choose “Show one more level” to open folded branches one level at a time or “Show one fewer level” to hide the deepest layer. Undo each step separately. In a mirror, the cursor stays in the same copy. Assign your own shortcuts in Settings.
  - **Markers keep pace with text**: bullets, checkboxes and the marker column scale with the outline font without changing indentation. Fold arrows stay clear of checkboxes at every size.
- **Editor**
  - **Shortcuts for highlight and strikethrough**: Press ⌘⇧B to highlight and ⌘⇧X to strike through (Ctrl+Shift on Windows and Linux). Both can be changed in Settings.
  - **See which style you are typing in**: At the edge of styled text, a small foot on the caret shows that the next letter takes that style. Press the same format key to step out or back in.
  - **Pick colors from the keyboard**: Press ⌘/ (Ctrl+/ on Windows and Linux) to open the format bar, then 1–7 for a color, 0 for none, Backspace to clear all formatting, or Enter for the last color. With nothing selected, a color applies to what you type next instead of the whole bullet.
  - **Floating format bar**: Select text with the mouse to apply bold, italic, strikethrough, highlighting, inline code or a link. Press Esc once to hide the bar without losing your selection.
  - **Nested tags**: organize tags into hierarchies with `/` (such as `#work/design` or `#项目/设计`). Searching or clicking a parent tag also finds its subtags, tag completion displays the tree with indented children, and renaming a parent tag updates all of its subtags together.
- **Agent**
  - **Write in several places at once**: hand the agent one outline and say whether it goes under an existing bullet, right after one, or at a position — no more counting depths and indexes.
  - **Mirrors, stars and folds on creation**: a new bullet can be a live mirror of another, join the starred list, start folded, or be created as a heading, todo or quote.
  - **Many small edits in one go**: send scattered changes across the outline (text, notes, stars, folds, moves, deletes, turning a bullet into a mirror) and either all of them land or none do — one undo restores everything. Inside a bullet you can also replace just a few words instead of rewriting it.
  - **Pictures included**: bullets can point at images in the image folder, and adding, swapping or deleting pictures can ship in the same batch.
  - **Read outline images**: agents can inspect photos, screenshots and vector diagrams already inside your outline (including in read-only mode, without setting an image folder), automatically rendered and scaled to a comfortable size.
  - **Custom agent instructions**: add your own rules in Settings → Agent (such as which page to check first or when to ask before deleting); Flowie appends them to its default MCP instructions whenever agent access is enabled.
  - **Built-in HTTP MCP server**: connect remote or local HTTP/SSE AI clients directly from Settings → Agent (with port selection, loopback-only default, optional remote access, and a copyable Bearer token).
  - **Read, edit, write back**: reading a subtree to the agent can carry bullet identity, mirrors, folds and stars, so writing it back keeps them.
- **Reading**
  - **Resize outline text**: use the keyboard to increase, decrease or reset text size without scaling the rest of the interface. In the Windows app, you can also hold Ctrl and turn the mouse wheel over the active outline.
- **UI**
  - **Quick light/dark mode toggle**: switch between light and dark mode anytime from the command palette or with `⌘⇧L` (`Ctrl+Shift+L` on Windows and Linux), searchable by theme and light/dark phrases in both the command palette and Settings → Shortcuts, keeping your chosen light and dark themes.
  - **Hide the sidebar illustration**: Turn off **Sidebar illustration** in **Settings → Appearance** to remove the landscape at the bottom of the sidebar and give your outline more room.
- **iOS**
  - **Progress and counts**: Headings show how many of their to-dos are done, and a folded bullet shows how many children it hides. Tap the number to unfold it.
- **Windows**
  - **Installer**: Set Flowie up without an administrator account, open it from the Start menu, and double-click `.flowie` packages to import them. Updates keep the installed copy current, and uninstalling leaves your outline in place. The portable zip is still available.

### Changed

- **Agent**
  - **Breaking change: six MCP tools**: Refresh the tool list and update saved prompts. Search and favorites now use `read`, which returns compact JSON and can include links to open a node in Flowie. Send edits together with `write` for one-step undo. The old tool names are no longer available.
  - **App icon in MCP clients**: connected AI assistants now display Flowie's icon alongside the server name and work smoothly with both the latest and earlier MCP clients.
- **UI**
  - **Softer sidebar edge**: Long sidebar lists now fade gently into the sky above the hills instead of being cut off mid-row. Scroll to the end and the last row is fully clear.
  - **Clearer focused inputs**: The whole underline of a text field turns dark while you type in it, instead of only a short stroke on the left.
  - **Foldable Settings sections**: Click anywhere on a section heading in the Settings sidebar to fold or unfold it. Folded sections stay folded next time, and search still finds everything inside them. Section headings in both sidebars no longer have a line beside them.
  - **Paper Trash**: A clear title and empty state explain where deleted bullets go. Hovering over Restore or Delete highlights that bullet’s entire row.
  - **Steady Home label**: The Home label stays aligned when you switch between an outline and built-in pages such as Trash.
  - **Gentler page changes**: Only the new content fades in when you open Trash, What's New or Settings. Back and Forward restore your place immediately. With Reduce Motion on, all three pages appear instantly.
  - **Shared outline sidebar across Trash and What's New**: opening Trash or What's New now keeps your outline sidebar right where it was—preserving its open or collapsed state, width, expanded folders, and scroll position—so you can toggle or resize it, use the narrow-window drawer, or click Home, a starred page, or any outline page to jump straight back.
  - **Smooth Paper motion**: Opening and closing the sidebar glides smoothly without shifting or rewrapping outline text, narrow windows slide the sidebar drawer with a fading backdrop, and menus, popovers, the command palette, dialogs, folds, checkboxes, page zooms, and scrolling settle gently while staying immediately responsive to typing and clicks and snapping instantly when Reduce Motion is enabled.
  - **Comfortable page margins at every width**: Narrow, Medium, and Full reading widths now keep generous horizontal margins on both sides—never sitting flush against the sidebar or window edge—even on narrow windows or zoomed pages, with rounded editing and selection bands tucked inside the margins while the scrollbar stays at the window edge.
  - **Unified top bar**: On Mac, the window controls, sidebar toggle, and Back and Forward arrows now share the top row of the sidebar, while the page header gives the full breadcrumb trail from Home on the left and Star and Calendar on the right. Collapsing the sidebar or narrowing the window moves those navigation buttons smoothly into the page header, and Settings, Trash, and What's New use the same top bar with a one-click Home link.
  - **Cleaner, scrollable context and format menus**: Right-click bullet menus now open straight to the block-type icon bar and a single scrollable list of actions without repeating the bullet text or timestamps, dock directly above or below the row without covering it, scroll smoothly with the mouse wheel, arrow keys, or by resting the pointer near the top or bottom edge with subtle fade hints, and highlight the active item across the full row.
  - **Update dot on collapsed sidebar toggle**: When a desktop update is available while the sidebar is collapsed or in narrow-window mode, a subtle accent dot now appears on the sidebar toggle button in the top bar.
  - **Paper palette and seamless sidebar**: Updated Flowie Light and Flowie Dark to warm paper surfaces with pine-green accents, separated the sidebar and editor purely by background tone without a divider line, and softened the editing row highlight across light and dark themes.
  - **Default fonts**: Text, headings and code use your system's own fonts. On Linux, headings are now bold and code is monospaced.
  - **Heading font**: Pick a font for page titles and headings in Settings → Appearance. By default they follow the outline font.
  - **Paper-styled inline capsules**: Dates now appear in warm amber-red with a calendar icon, switch to a clock icon in alert red when overdue and revert once completed; mentions share pine green with internal links; tags use soft gray, and highlights use rounded yellow capsules.
  - **Sunrise and moonrise**: When you switch between light and dark modes, the sun and moon take turns rising over the sidebar hills as birds and ripples drift gently.
  - **Sidebar search box, landscape, and tool dock**: The sidebar now leads with a "Search & Jump" box as the unified search entry, removes the border between sidebar and page, extends the mountain landscape seamlessly behind a left-aligned icon-only tool dock (Settings, Trash, Today, Command Palette) with shortcut tooltips, and falls back to a plain hairline-divided dock on short windows.
  - **Saved searches in Starred**: Star a query directly in Search & Jump or its results to save it under Starred in the sidebar with a search icon; clicking a saved search runs it across the entire outline, and starred pages now use page icons.
- **Updates**
  - **Quiet update indicator in the sidebar dock**: Available updates now appear as a compact version pill on the right side of the sidebar dock (with download progress while updating) instead of a top banner, opening the release notes dialog on click while keeping Check for Updates available from the command palette and Settings → About.
- **Editor**
  - **In-place math rendering with a compact LaTeX bar**: Inline (`$…$`) and display (`$$…$$`) formulas always stay rendered in the outline with atomic cursor navigation and a subtle outline while editing. Type `$` directly in text (or a second `$` for display math), click or drag-select a formula, or press F2 / `/math` to open the compact LaTeX bar right below the formula—which starts with the caret at the end, jumps between brackets with Tab, widens before wrapping, scrolls internally when tall, keeps the last valid in-place render on syntax errors, commits on Enter with focus returning after the formula, cancels cleanly on Esc or empty Backspace, and puts copy/unwrap actions in the right-click menu while leaving escaped `\$`, pasted prices, code blocks, and IME intact.
  - **Always-rendered rich text while editing**: Bold, italic, underline, strikethrough, colored text, inline code, and links now stay styled with their syntax hidden as you click, move the cursor, select across styles, type with an input method, split bullets, copy, or undo—without text jumping sideways when entering or leaving formatted words.
  - **Edit inline capsules without losing their pill styling**: dates, internal and external links, `@mentions` and `#tags` now stay rendered as styled capsules while editing a bullet. Clicking a capsule (or pressing Enter or F2 on it) opens a compact popover directly beneath it to edit dates on a month calendar with Today, search pages or URLs and unlink links, pick `@mentions`, or rename nested `#tags` with affected-count previews—with full Chinese IME support and single-step undo on commit.
  - **Edit highlights and inline code as plain text**: Clicking one places the caret, and Enter splits the line there. Right-click for the actions that were in the popover. Pressing a format key before typing no longer leaves stray symbols in the line, and one undo removes the text together with its style.
  - **Frameless selection and calm editing**: selected bullets highlight seamlessly without borders, and the bullet being edited shows a full-width light tint with no outline across both light and dark themes.
- **Settings**
  - **Switching sections**: The new form fades in gently and is ready to use right away. Previewing a section in the drawer keeps your place in the current form. Reduce Motion skips the fade.
  - **Unified Paper sidebar in Settings**: opening Settings now automatically shows its section list in the same sidebar frame as your outline—complete with the mountain landscape, bottom tool dock, resizable width, and narrow-window drawer—and restores your outline sidebar exactly as you left it when you return.
  - **Clearer tab and section organization**: opening Settings now lands on General with Language right at the top, moves Data and the settings file into General, groups Editor options into Writing and Layout, and places About at the bottom of the sidebar.
  - **More room on narrow screens**: use the section picker to give forms the full width. In settings search, use the arrow keys to move through matching sections and Enter to open your choice.
- **Search**
  - **See why a command or template matched**: The command palette highlights the match and shows an English command name if that is what matched in a different display language. Template results show the matching text or path.
  - **See the match in context**: Search & Jump shows the matching line of a multiline bullet. Long lines shift to show the hit without splitting accented letters or emoji. Opening the result still takes you to the original bullet.
  - **Page through visible results**: In Search & Jump and the command palette, Page Up and Page Down move by the number of full rows that fit, even after you resize the window or change the text size.
  - **A gentler command palette entrance**: the backdrop fades in briefly without moving the panel or delaying typing, and stays still with reduced motion.
  - **A steadier command palette**: switch between bullets and commands without the search box shifting sideways. On narrow windows, results give the label and shortcut priority.
  - **Match count at a glance**: the in-page search box shows how many bullets match, and tells you when it is still searching.
  - **Refine page searches in large outlines**: Adding to a search updates the existing matches in batches, leaving time for typing and painting between batches. Enter, Next and Previous wait for the updated results. If you press several keys, Flowie goes straight to the final match.
- **Outline**
  - **Less work for backlink lists**: Edits that do not affect the links or their order no longer make Flowie sort the list again. Titles and paths still update as you edit.
  - **Inline query sources**: A fine line below a source name connects consecutive results from the same parent. Hover over the line to see the name.
- **iOS**
  - **Formatting stays formatted**: Bold, links, colors and other formatting keep their look while you type, instead of turning into symbols. Deleting, copying and Return keep the formatting intact.
  - **Liquid Glass bars**: The floating bars, the row of keys above the keyboard and the undo message now use the system's glass, and follow Reduce Transparency and Increase Contrast.
  - **Heading font**: Choose the system font, a serif or a rounded face for titles and headings in Settings → Appearance.
  - **Reduce Motion everywhere**: With Reduce Motion on, the sidebar, page slides, bars, calendar and undo message change at once instead of animating.
  - **Easier to tap**: Calendar arrows, sidebar buttons and the keys above the keyboard have larger touch areas.
  - **Paper colors**: The default light and dark themes use the desktop Paper palette. Selected dates and Quick Capture buttons use contrasting text and icons.
  - **Theme picker**: Settings scrolls the current theme into view. Cards preview a miniature outline, make room for larger text and show the Eye-Care label only once.
- **macOS**
  - **Separate DMG installers**: Mac releases now ship as separate Apple Silicon and Intel `.dmg` disk images instead of a universal `.zip`.

### Fixed

- **Search**
  - **Keep your place in Jump**: After you star or unstar a search, Enter still opens the page you highlighted.
  - **Time filters**: Adding a word to `changed:1m` now drops bullets that have just passed the one-minute mark. With `-changed:1m`, those bullets now appear.
  - **Clearer matches**: Highlighted words and command descriptions are easier to read in dark themes, even on the selected row.
  - **Template abbreviations**: The template list now highlights matching text in abbreviations like `/weekly`, even near the end of a long one.
- **macOS**
  - **Clean IME reset on cancel**: Canceling Chinese IME composition via external updates or shortcuts while staying in the same field now reliably clears the macOS input-method candidate state without interrupting active composition or leaking into the next keystroke or field.
  - **Quit on first ⌘Q**: Pressing `⌘Q` (or choosing Quit from the menu or command palette, including from Quick Capture) now quits Flowie immediately instead of only closing the main window, while still prompting if saving fails.
  - **Crisper small app icon**: Removed a light-gray outer rim around the app icon on standard-resolution Mac displays.
- **Updates**
  - **macOS auto-update**: In-app updates on Mac now pick the package matching your chip architecture and install directly from the `.dmg` disk image.
- **Browser**
  - **Browser navigation**: The web app leaves `⌘⌥←/→` on Mac and `Alt+←/→` on Windows and Linux to the browser. Use the page arrows or command palette to go back and forward in Flowie, or set your own shortcuts in Settings.
  - **Follow the system selection**: Type, paste or start composing immediately after selecting text in the outline or Find. The edit now replaces the selected text, even next to emoji, instead of landing at the previous caret.
  - **Select All after pasting**: After pasting with a custom shortcut, you can use the system’s Select All and type to replace the entire field.
  - **Upright math**: Formulas in the web version no longer draw numbers, brackets and operators in italics.
- **Editor**
  - **Input methods keep the style**: Text composed at the end of bold, highlighted or colored text now stays in that style, like text typed directly. So does text that replaces the last selected letters of a style.
  - **Menus come back after a typo**: If nothing matches what you type after `/`, `#` or `@`, the menu returns as soon as you delete back to something that does.
  - **Text stays put when you start editing**: Clicking into a bullet with tags, dates, links or formulas no longer shifts its words or rewraps the line, and Chinese punctuation is spaced the same in every bullet.
  - **Inserting images**: If you switch bullets or the insertion point moves while you choose images, Flowie cancels the insertion instead of adding the images in the wrong place.
  - **Replacing images**: If the original picture is removed or replaced while the image menu or file picker is open, Flowie leaves the newer changes alone. You can still change the caption while choosing a file.
  - **Keep the link selected**: Press Esc after opening a link with F2 to discard changes and keep the whole link selected. Enter still saves and leaves the caret after the link.
  - **Chinese punctuation**: In entries with tags or formulas, sentence-ending punctuation stays with the preceding Chinese character, and opening brackets wrap with the following one. Clicking just before a full stop keeps the caret outside a preceding bold span.
  - **Keep a stale formula draft from overwriting edits**: If the original text changes or a mirror points elsewhere while the LaTeX bar is open, Flowie blocks the save and keeps the draft available to copy.
  - **Formulas in mirrors**: If a mirror switches to another bullet while the formula menu is open, converting to plain text no longer changes the new bullet or its note.
  - **Steadier Chinese IME input**: While composing with an input method, Flowie pauses automatic formatting, inline link popups, and fullwidth bracket conversions until you commit your text, aligns the candidate window beside bold markers, links, and formulas, and drops unfinished composition without committing stray pinyin or overwriting newer edits when you press Esc, switch windows or pages, or open a menu or palette.
  - **Typing in mirrors**: If a mirror switches to a different bullet while you compose text, unfinished input no longer carries over to the new bullet or its note.
  - **Nested formatting and link creation while editing**: Toggling bold, italic, or other inline styles inside colored or styled text no longer duplicates outer markers or produces malformed asterisks, creating a link from styled text keeps its label clean without leaking formatting symbols, and formatting or link actions over bracketed labels or unsupported partial ranges inside inline code, formulas, or existing links are safely ignored without losing brackets, breaking URLs, or clearing your selection.
  - **Checking stays put**: Checking off a todo in an inline query, or anywhere else on the page, no longer scrolls the page back to the bullet you were editing.
  - **Checking a task while it changes**: If a task disappears, changes source or is checked elsewhere during a click, releasing the mouse no longer crashes Flowie, checks another task or reverses the change. This also applies to inline query results.
  - **Selecting beside formulas**: Selecting text with the mouse on a line that contains a formula now lands on the character under the pointer, so dragging leftwards reaches the first Chinese or Japanese character.
  - **Dollar signs in prices and links**: Pasting a list after a price or URL containing `$` now creates separate bullets as usual. Selecting text after such a URL also brings up the format bar.
  - **Delayed pastes**: If you change the selection, start composing text, or switch to another field while Flowie reads the clipboard, the paste is canceled. It also stops if the original text changes or a selected mirror is removed or points elsewhere.
  - **Capsule drafts survive scrolling**: Scrolling past the top, bottom, or on a short page no longer closes an open link or capsule editor, and scrolling a longer page safely saves valid changes without snapping back while preserving invalid drafts, active IME composition, and focus.
- **iOS & Browser**
  - **Deleting a mirror**: Deleting a mirror now removes only that mirror; the original bullet and everything under it stay.
- **Quick Capture**
  - **Floating window border**: Fixed doubled outlines at rounded corners, the footer background extending beyond the rounded corners, and a dark rectangular frame remaining on Windows 10.
  - **Floating window appearance**: Unified rounded corners and shadows for the Quick Capture window on Windows and Linux.
- **UI**
  - **Sidebar follows the page**: When you open a page from search, a link or Back and Forward, the sidebar scrolls to it if it is out of view. Clicking a page in the sidebar leaves the list where it is.
  - **Template confirmations**: Saving or removing a template with a long name now shows a short preview instead of repeating the whole first line.
  - **Template list paging**: Page Up and Page Down now move by the number of templates that fit on screen. Resizing keeps your selection visible, and filtering brings the first match back into view.
  - **Clearer search prompts**: The hints in Search & Jump, Commands, and Templates are easier to read before you start typing.
  - **Text fields keep confirmed text on IME blur**: Unfinished input-method composition in search, settings, and dialog text fields no longer overwrites the existing value or leaks stray pinyin when focus moves away; canceling restores the previous text and selection, while committing updates the field once.
  - **Pasting in text fields**: If you start typing, change the selection or leave a field before a paste arrives, it no longer overwrites your new input.
  - **Calendar opens right beneath its button**: Clicking the top-right calendar button (or opening it via shortcut) now fades the calendar in directly below the button from the very first frame—never flashing in the top-left corner—across sidebar toggles, in-page find, and window resizing.
  - **Inline capsules stay clear of surrounding text**: dates, links, `@mentions`, `#tags`, and highlights now reserve their horizontal padding and leading icon width in layout, so text immediately before or after a pill (such as `!!` before a date) is never covered in either reading or editing view.
  - **Quick Capture from command palette**: Choosing Quick Capture from the command palette, menu bar, or in-window shortcut now opens the panel reliably instead of crashing.
  - **Long command names**: When a match falls near the end of a long name, the command palette now shows the matching words and nearby text instead of just the beginning.
  - **Recording and typing with custom shortcuts**: Pressing an active global shortcut such as `⌘⇧L` while recording in Settings → Shortcuts now captures the key instead of running the command, and binding a plain or shifted character key no longer swallows typing in bullets or text fields.
- **Outline**
  - **Long page titles stay readable**: After you zoom in on a very long bullet, scrolling a little no longer makes it vanish. It fades only as its last line leaves the page.
  - **Smooth multi-row changes**: Indenting, outdenting or folding several rows at once no longer makes the whole group flash.
  - **Selection survives Tab**: After you indent several selected rows, they stay selected, so you can press Tab or Shift+Tab again.
  - **Caret after folding**: When showing levels 1–3 hides the row you are editing, the caret moves to the parent you can still see. Selected rows follow the same rule.
  - **Trackpad and wheel scrolling**: Trackpad motion follows your fingers. Mouse wheel scrolling keeps small steps on 60 Hz and 120 Hz displays, changes direction without trailing and stops at the top or bottom. Flowie respects Reduce Motion.
  - **Page find**: Enter goes to the first matching bullet, not its parent. In Reading Mode, Next and Previous cycle through matches and keep the current row highlighted. Jumping to a distant match now brings it into view even when nearby bullets wrap across several lines.
  - **Smoother scrolling through rich text**: Long Chinese paragraphs with tags or formulas scroll more smoothly without changing where the lines wrap.
  - **Long outlines**: Once the visible rows are laid out, Flowie stops polling for more layout work and redrawing idle pages.
  - **Accurate large scroll round-trips**: fast large jumps across long outlines with mixed row heights return cleanly to where you started when reversing direction.
- **iOS**
  - **Undo after deleting**: The undo message no longer vanishes at once when you delete the bullet you are typing in.
  - **Crisp page titles**: The top of a page no longer fades out under the floating bar, which had left iPad titles half gray.

## [1.2.3] - 2026-12-10

### Added

- **Updates**
  - **Auto-check**: Desktop and `flowie.org` check for new releases quietly in the background with an unobtrusive top banner.
  - **Release notes window**: Click the banner to read what's new—including any versions missed since your last update on open-source builds—and update in one click (or save and refresh in the browser).
  - **Mac App Store**: Store builds check the App Store directly and take you straight there to update.
  - **Settings & channel**: Settings → About lets you check anytime or choose whether to receive candidate builds.
- **Sidebar**
  - **Expand or collapse all**: Two buttons beside Outline in the sidebar open every level of the sidebar tree or close it back down, without changing the folds in your outline.
  - **Fold sections**: Click Starred or Outline in the sidebar to fold that section on its own; the sidebar remembers it after a restart.
- **Editor**
  - **One panel for every capsule**: Right-click a capsule, or press `F2` with the caret on it, to edit what it holds: a link's text and address, a page link's text (with a reset to the page title), a date with a month calendar, or inline code. Copy, unlink and unwrap sit underneath; `↩` applies, `Esc` cancels.
  - **Rename a tag everywhere**: Editing a `#tag` or `@mention` in the panel renames every use in the outline at once, shows how many it will change, and undoes in one step.
- **Images**
  - **Image panel**: Right-click an image to edit its caption, replace the picture, copy it, or save it as a file.

### Changed

- **Search**
  - **Breadcrumbs keep the search**: With text in the search field, clicking a breadcrumb moves to that level and keeps filtering by the same search instead of clearing it.
- **Editor**
  - **Folds undo together**: Expanding or collapsing several bullets in a row now undoes in one step, so ⌘Z reaches your last edit sooner.
  - **Capsules open on click**: Clicking a link, `#tag`, `@mention`, or date capsule opens or searches it whether or not you're editing that line; `⌥`-click selects a link instead, and `⌥`-double-click opens its edit panel.
- **Shortcuts**
  - **Easier fold levels**: On Mac and iPad, show 1–3 levels with `⌃1`–`⌃3` and expand everything with `⌃0`, instead of the three-key `⌘⌥` versions.

### Fixed

- **UI**
  - **Search field focus**: The header search field no longer shows a stray square frame around its rounded corners when focused.
- **Editor**
  - **Return inside mirrors**: Pressing Return on a bullet inside a mirror now puts the cursor on the new bullet instead of losing it.
  - **Undo folding by click**: Expanding or collapsing a bullet by clicking its arrow can now be undone and redone right away, even when no bullet was being edited.
  - **Formula baseline**: A short inline formula on a line of its own, such as a lone `$\cdot$`, now sits on the text baseline instead of floating near the top of the line.
- **Browser**
  - **Edge drag scrolling**: Dragging bullets toward the top or bottom edge in the browser version scrolls the page instead of freezing it.
  - **Option shortcuts on Mac**: In the browser on a Mac, shortcuts that use Option with a letter or digit, such as `⌘⌥K` for a link and `⌘⌥R` / `⌘⌥T` for reading and typewriter mode, work again.

## [1.2.2] - 2026-12-09

### Changed

- **Sync**
  - **Faster catch-up**: Large syncs no longer freeze the window, and remote text edits no longer jolt the current page.
  - **Less disk churn**: Synced outlines open faster, use less memory, and save batches in fewer steps.
  - **Pipeline fetching**: Catching up after time offline loads the next batch while the current one finishes applying.
- **Editor & Outline**
  - **Smooth local edits**: Creating, moving, deleting, and folding bullets on pages with mirrors stays fast without re-laying out the page.
  - **Outside edits**: Changes from an AI assistant, import, another window, or another device update only affected rows and keep your view steady.
  - **Wide pages**: Bulk-deleting, indenting, or moving hundreds of bullets in long lists is dramatically faster.
- **Performance**
  - **Large pages**: Opening or zooming into a page with thousands of bullets no longer causes prolonged redraws.
  - **Faster startup**: The desktop window opens faster when loading large outlines.
  - **Numbered lists**: Long numbered lists scroll smoothly on both desktop and iOS.
  - **Browser saving**: Typing in the browser saves once you pause instead of on every keystroke.
- **Search & Links**
  - **Live results**: Active search results update in place on outside edits and fold toggles without losing your scroll position.
  - **Quick Jump**: `⌘K` and `[[` suggestions stay fast after thousands of edits and search smoothly while you type.
  - **Lighter mentions**: `#`, `@`, and `[[` completions open faster and use less memory.
  - **Paged backlinks**: "Linked from" and "Mirrored in" show the first 50 entries with a button to load more.

### Fixed

- **Search**
  - **Date filters**: `date:`, `before:`, and `after:` are much faster on large outlines.
  - **Editing item**: The bullet you are editing appears in search results only if it matches (and stays visible while you edit from results).
- **UI**
  - **Windows Quick Capture**: Removed the square dark outline around the rounded Quick Capture panel on Windows 11.
  - **Agent scrolling**: Following an AI assistant's edits on a long page now scrolls all the way to newly written bullets.

## [1.2.1] - 2026-12-08

### Changed

- **Performance**
  - **Lighter outlines**: Large 250k-bullet outlines open faster and use ~100 MB less memory.
  - **Faster search**: Searching, `⌘K` Quick Jump, and `[[` suggestions respond faster while typing and stay fast after local edits.
  - **Instant splices**: Adding, deleting, reordering, folding, and undoing bullets on large pages updates only affected rows.
  - **Bulk operations**: Wide imports and permanent Trash cleanup run noticeably faster.

### Fixed

- **Editor**
  - **Math scrolling**: Moving or adding bullets below tall multi-line formulas no longer jumps the scroll position.
  - **Link cursor**: Stepping left or right past a `[[…]]` link next to a formula lands cleanly beside the link.
  - **Note selection**: Pressing `Shift+↑` / `Shift+↓` at the edges of a note stays inside the note.
- **Outline**
  - **Drag & drop**: Dragging single or multi-selected bullets stays smooth on huge outlines, auto-scrolls at edges, and cancels cleanly on `Esc` or right-click.
  - **Mirror drops**: Dropping or indenting under a mirror adds to its source and blocks invalid loops cleanly.
  - **Large outlines**: Single-row edits and animations stay smooth on 250k+ expanded rows.

## [1.2.0] - 2026-12-08

### Added

- **UI & Navigation**
  - **Command palette**: Press `⌘⇧K` (or `Ctrl+Shift+K`, or type `>` in `⌘K`) to search and run any command with keycap hints and live toggle states.
  - **Outline sidebar**: Toggle a resizable **Starred** and **Outline** tree with `⌘\` (`Ctrl+\`) without disturbing outline fold states.
  - **Child expansion**: Expand nested sub-bullets inline inside search hits and backlinks.
  - **Built-in themes**: 12 curated light, dark, and eye-care themes with live preview cards in Settings → Appearance.
- **Quick Capture**
  - **Global panel**: Press `⌘⇧Space` (or `Ctrl+Shift+Space`, tray menu, or `flowie --capture`) from anywhere to capture multi-bullet notes, formatting, math, `/` commands, and `[[` links without leaving what you're doing.
  - **Destinations**: Switch between Today's Journal, Home, and Starred, save in one step, or auto-keep drafts on dismiss.
- **Editor & Math**
  - **Templates**: Mark any bullet or subtree as a template with a custom name and `/` trigger, auto-expanding `{{date}}`, `{{time}}`, and `{{weekday}}`, and manage all templates from the Outline menu.
  - **Inline queries**: Write `{{query …}}` (or `/query`) to embed live, paginated search lists with interactive checkboxes.
  - **Capsules & aliases**: Click, right-click, hover-preview, or rename `[[…]]` links, `#tags`, `@mentions`, and dates inline; renaming a bullet keeps default links in sync.
  - **CJK trigger**: Typing `【【` in Chinese input methods opens `[[` link completion automatically.
  - **Focus modes**: Typewriter mode (`⌘⌥T`) centers the active line; Reading mode (`⌘⌥R`) prevents accidental edits.
  - **Copy plain text**: Press `⌘⇧C` (`Ctrl+Shift+C`) to copy bullets or subtrees without Markdown markers.
  - **Math alignment & warnings**: Left- or center-align display equations in Settings → Editor, with hover diagnostics on malformed formulas.
- **iOS**
  - **Themes & colors**: All 12 light, dark, and eye-care themes synced 1:1 with desktop, plus a Monday-first calendar and warm-paper palette.
  - **Rich editing**: Headings, to-dos, numbered lists, quotes, code cards, soft line breaks, seven text colors, live mirrors, images, SVG, and multi-select actions.
  - **Inline completions**: Full `/`, `[[`, `#`, and `@` completions (with desktop template names) and fault-tolerant formula rendering.
  - **Import & onboarding**: Supports Markdown, plain text, OPML, and `.flowie` packages, plus a concise first-launch interactive tutorial.
- **Desktop**
  - **CLI options**: Supports `--help` and `--version` with clear error reporting on invalid flags.

### Changed

- **Shortcuts & Menus**
  - **Symmetric pairs**: Standardized shortcuts across Jump/Commands (`⌘K` / `⌘⇧K`), Code/Math (`⌘E` / `⌘⇧E`), Today/Home (`⌘⇧T` / `⌘⇧H`), Reading/Typewriter (`⌘⌥R` / `⌘⌥T`), Folding (`⌘⌥1–3` / `⌘⌥0`), and Copy/Plain Copy (`⌘C` / `⌘⇧C`).
  - **Cleaner menus**: Grouped Text Color and Block Type into Format submenus, aligned keycap modifier order, and shared one unified icon set across menus and `/` commands.
- **Editor & Outline**
  - **Pills & math**: `#tags`, `@mentions`, and dates keep steady character widths while editing; formulas stay typeset until your cursor enters them and show errors only on broken parts.
  - **Link labels**: `[[` links pick concise concept names instead of cutting mid-word and compact long pills cleanly when not editing.
  - **Backlinks & breadcrumbs**: Clicking a backlink opens its parent page with the item highlighted; backlinks wrap across lines with Show more/less and hover previews.
- **Performance**
  - **Large outlines**: Faster `⌘K` jump, `#`/`@`/`[[` completion, incremental undo, bulk fold, and inline queries on 250k-bullet workspaces.
  - **Browser**: Smaller initial download with cached fonts and offline support.
- **iOS**
  - **Navigation**: Floating top bar, thumb pill (**Today**, **Up**, **Jump**), quick `+` capture, compact keyboard bar, `4×3` format grid, pinch-to-fold, and desktop-aligned hardware keyboard shortcuts.
  - **Adaptive iPad**: Switches smoothly between single-pane, centered column, and two-pane layouts.
- **Tutorial & Website**
  - **Hands-on tutorial**: Reorganized into Quick start, Interactive labs, Example setups, and Reference.
  - **flowie.org**: Unified bilingual guides, blog, downloads, changelog, and browser preview at <https://flowie.org>.

### Fixed

- **Editor**
  - **Multi-line paste**: Pasting multi-line text into quotes, notes, or equations keeps it inside a single bullet without breaking block types.
  - **Formulas & currency**: Incomplete equations no longer crash on blur, and `$5` prices beside formulas no longer swallow surrounding text.
  - **Inline editing**: Guarded code blocks against formatting/links, refined `***` and `$` toggles, and kept word movement safe across colored text and notes.
- **Outline & Search**
  - **Keyboard isolation**: Pressing `Enter` in palettes, `⌘K`, search, or export no longer splits bullets underneath; first `Esc` clears Settings search.
  - **Large selections**: Block selection (`⌘A`, `Shift+Arrow`) and search filtering stay stable on very large pages.
  - **Mirrors & completions**: Mirrors follow their source block type, completed branches stay consistently hidden unless queried, and date filters validate calendar dates cleanly.
  - **Zoom & scroll**: Returning up multiple levels restores earlier scroll positions cleanly without jumping.
- **UI & Platforms**
  - **Desktop UI**: Fixed Settings width, `← Back` placement, theme card truncation, high-contrast borders, dark-mode control contrast, and alignment across bars and gutters.
  - **Browser scaling**: Fixed 2x magnification and pointer offsets in high-DPI browser views.
  - **iOS UI**: Fixed safe-area clipping, keyboard bar alignment, 6-week calendar scrolling, Jump sheet headers, SVG labels, and theme contrast.

## [1.2.0-rc.1] - 2026-12-07

### Added

- **UI & Navigation**
  - **Command palette**: Search and run any command via `⌘⇧K` (or `>` in `⌘K`), with shortcuts shown in `/`.
  - **Outline sidebar**: Toggle a resizable **Starred** and **Outline** tree with `⌘\`.
  - **Child expansion**: Expand child bullets directly inside search results and backlinks.
  - **Built-in themes**: 12 curated light, dark, and eye-care themes in Settings → Appearance.
- **Editor**
  - **Templates**: Mark bullets or subtrees as templates with automatic date and time expansion via `/`.
  - **Embedded queries**: Render live search lists inline with `{{query …}}`.
  - **Focus modes**: Typewriter mode (`⌘⌥T`) and read-only Reading mode (`⌘⌥R`).
  - **Plain copy**: Copy text without Markdown markers via `⌘⇧C`.
  - **Math alignment**: Left- or center-align display equations in Settings → Editor.
- **iOS**
  - **First preview**: 12 synced themes, calendar picker, rich block types, inline completions, live mirrors, images/SVG, multi-select, import/export, and inline math.

### Changed

- **Shortcuts & Menus**
  - **Unified pairs**: Aligned cross-platform shortcuts (`⌘K` / `⌘⇧K`, `⌘E` / `⌘⇧E`, `⌘⇧T` / `⌘⇧H`, `⌘⌥R` / `⌘⌥T`, `⌘⌥1–3` / `⌘⌥0`, `⌘C` / `⌘⇧C`), Format submenus, and shared action icons.
- **Editor & Outline**
  - **Pills & math**: Steady-width `#tags`, `@mentions`, and dates; formulas expand only at the cursor.
  - **Backlinks**: Group by parent path and open in parent context with single-line snippets.
- **Performance & iOS**
  - **Large outlines**: Faster search, folding, and completion on hundreds of thousands of bullets; smaller browser download.
  - **iOS shell**: Floating navigation, quick `+` capture, `4×3` format grid, pinch-to-fold, adaptive iPad split view, and hardware keyboard shortcuts.
- **Website**
  - **flowie.org**: Unified docs, downloads, changelog, and browser preview at <https://flowie.org>.

### Fixed

- **UI & Platforms**
  - **Desktop UI**: Fixed Settings width, `← Back` placement, control contrast, alignment, and Chinese quotes.
  - **Browser scaling**: Fixed 2x magnification and pointer offsets in high-DPI browser views.
  - **iOS UI**: Fixed safe-area clipping, calendar grid, Jump sheet headers, and SVG dark mode.
- **Outline**
  - **Zoom & scroll**: Preserved scroll positions when zooming out and eliminated upward-scroll jumps on long paragraphs.

## [1.1.9] - 2026-12-06

Special thanks to [@zxhd863943427](https://github.com/zxhd863943427) for the detailed feedback, reproducible test corpora, and patient testing in [Discussion #34](https://github.com/wesleyel/flowie/discussions/34) that helped track down these edge cases and large-outline bottlenecks.

### Changed

- **Editor**
  - **Code paste**: Pasting multiline snippets into a code bullet keeps them in one bullet with indentation intact.
  - **Code export**: Markdown code blocks round-trip cleanly as single code bullets.
- **Performance**
  - **Fast open**: Large outlines show the first screen immediately while off-screen layout finishes smoothly.
  - **Live search**: Typing continuously in search updates cleanly without waiting for earlier queries.

### Fixed

- **Window & Navigation**
  - **Maximized state**: Windows closed while maximized reopen maximized cleanly.
  - **Quick Jump**: Arrow navigation stops cleanly at list ends and keeps selection visible after resizing.
  - **History**: Back and Forward restore your reading scroll position even when the cursor is elsewhere.
  - **Zoom out**: Returning to a parent keeps the bullet you left visible near its previous position.
- **Outline & Scrolling**
  - **Bulk fold**: Expand all / Collapse all runs faster on pages with thousands of siblings.
  - **Branch menu**: Expand/collapse below affects only selected branches.
  - **Scrollbar**: Wheel distance and scrollbar dragging stay accurate all the way through long outlines.

## [1.1.8] - 2026-12-04

### Added

- **Editor**
  - **Duplicate**: Press `⌘D` (`Ctrl+D`) or use Outline → Duplicate to copy selected bullets right below.
  - **Exit note**: Pressing `Enter` on an empty last line of a note starts the next bullet.

### Changed

- **Editor & Shortcuts**
  - **Quiet markup**: Inline Markdown markers and link URLs stay hidden until your cursor touches them.
  - **Shift-Enter**: Consistently inserts a line break inside bullets and notes (`⌥Enter` / `Alt+Enter` enters notes).
  - **macOS keys**: Trash moved to `⌘⌥⌫`, inline math to `⌃⌘M`, and Mirror to `⌘⌥⇧M` (restoring `⌘M` Minimize).
- **Appearance**
  - **New themes**: Added Catppuccin Latte, Gruvbox Light, Catppuccin Mocha, Tokyo Night, and High Contrast Light/Dark (replacing Paper, Midnight, and Black).
  - **Split swatches**: Theme dots show both background and accent colors at a glance.
- **Agents**
  - **Image folder**: AI assistants now attach images directly by path from your configured image folder.

### Fixed

- **Editor**
  - **Double stars**: Typing `**` stays visible until closed instead of disappearing as empty italics.
  - **Link toast**: Copying a bullet link now formats its count properly.
- **Navigation & Browser**
  - **Return scroll**: Going back or zooming out restores the prior page's scroll position and bullet.
  - **Browser data**: Settings → About accurately shows where the browser outline is saved.

## [1.1.7] - 2026-12-03

### Added

- **Appearance**
  - **Themes**: Pick separate light and dark themes, or click **New Theme…** to customize your own in `settings.json`.
  - **Fonts & sizes**: Choose UI, outline, and code fonts independently, with separate UI and outline font sizes.
  - **Theme accent**: Option to keep each theme's built-in accent color.

### Changed

- **Settings**
  - **Card layout**: Grouped tabs into Options and Integrations with search filtering and grouped setting cards.

### Fixed

- **macOS**
  - **Menu bar**: Text selection and typing no longer cause the menu bar or Window menu to flicker.

## [1.1.6] - 2026-12-03

### Changed

- **Performance**
  - **Smoother typing**: Typing stays responsive on large outlines without lag.

### Fixed

- **Editor & Outline**
  - **Undo crash**: Fixed crashes when undoing/redoing deletes or changes to the focused bullet.
  - **Outside changes**: Deleting or shortening the active bullet via sync, agent, or undo safely clears stale popups and cursors.
  - **Move / Mirror**: Canceling or emptying a move/mirror to a new page no longer leaves empty pages behind.
  - **Large selection**: Selecting thousands of bullets no longer slows down responsiveness.
- **Shortcuts**
  - **Macros**: Fixed macros that open What's New, undo behavior, and rollbacks.

## [1.1.5] - 2026-12-02

### Added

- **Navigation**
  - **Page keys**: Added `PageUp` / `PageDown` scrolling and `Home` / `End` line-edge selection across outlines, search, and settings.

### Changed

- **Settings & UI**
  - **Full-page Settings**: Settings now joins Back/Forward navigation history, with inline Retry and unsaved-change prompts on errors.
  - **Unified layout**: Consistent visual controls across pages and settings.

### Fixed

- **UI**
  - **Secondary pages**: What's New and Trash now follow Content width and Line spacing settings.
  - **Empty pages**: Clicking below the title on an empty page reliably starts a new bullet; scrolling reaches the very bottom cleanly.

## [1.1.4] - 2026-12-02

### Added

- **Images**
  - **SVG support**: Image bullets now store, display, copy, and sync `.svg` files.

### Changed

- **Editor**
  - **Image bullets**: Inserting an image while editing turns that bullet into an image caption; Backspace at the start reverts it.

### Fixed

- **Sync Server**
  - **Help flag**: Passing `-h` or `--help` to `flowie-server` prints usage cleanly and exits normally.

## [1.1.3] - 2026-12-01

### Added

- **Editor**
  - **Line spacing**: Choose Normal, Wide, or Relaxed outline spacing in Settings → Editor.

### Changed

- **Settings & Editor**
  - **Editor tab**: Moved Content width to Editor and turned the paragraph-Enter control into a compact toggle.
  - **Shift+Enter**: Moves trailing text into the start of the bullet's note cleanly.
- **iOS**
  - **Customize Toolbar**: Drag-to-reorder toolbar sections with distinct active-state icons.

### Fixed

- **Editor & iOS**
  - **Math baseline**: Aligned inline formulas with surrounding text across fonts and line spacing.
  - **iOS toolbar**: Prevented long titles from squeezing toolbar buttons into system overflow menus and applied toolbar changes immediately.

## [1.1.2] - 2026-11-30

### Changed

- **Sync & Docs**
  - **Self-hosting**: Prebuilt `flowie-server` container images make one-command self-hosted deployment easier.
  - **Docs & site**: Refreshed documentation and website guides.

### Fixed

- **Browser & macOS**
  - **CJK input**: Fixed duplicate first letters in browser Chinese input and aligned the candidate window with the cursor.
  - **macOS signing**: Enabled Developer ID signing and Apple notarization for releases.

## [1.1.1] - 2026-11-29

### Added

- **Sync**
  - **Docker setup**: Added `Dockerfile` and `docker-compose.yml` to run a persistent self-hosted sync server in one command.

### Changed

- **Editor & Appearance**
  - **Paragraph Enter**: Pressing `Enter` inside a paragraph adds a line break first, and `Enter` on an empty line starts the next paragraph (configurable in Settings → Editor).
  - **Default width**: Content width now defaults to **Medium**.
- **Browser**
  - **Native parity**: Browser app now renders the exact same desktop interface smoothly with local offline storage and sync.

## [1.1.0] - 2026-11-29

### Added

- **Sync**
  - **Self-hosted sync**: Sync outlines, images, stars, and saved searches across computers in Settings → Sync with conflict recovery and cloud status icon.
  - **iCloud sync**: Automatic Apple iCloud sync on Mac App Store builds (macOS 14+) across Mac, iPhone, and iPad.
- **Browser**
  - **Browser preview**: Run Flowie directly in any modern browser with offline access, local storage, math, images, import/export, and optional sync.
- **Desktop**
  - **System tray**: Windows and Linux windows can hide to the system tray on close instead of quitting (configurable in Settings → General).

### Changed

- **Sync & Storage**
  - **Status card**: Unified sync status view in Settings → Sync matching the top bar icon.
  - **Data upgrade**: One-time outline upgrade with automatic local backup for sync readiness (Flowie 1.0.x cannot open upgraded files).
- **Browser & Export**
  - **Live browser**: Smooth scrolling on long pages, live sync updates while typing, and responsive layouts across screen widths.
  - **Markdown code**: Code bullets export cleanly as code blocks so re-importing preserves them.

### Fixed

- **Linux**
  - **AppImage**: Launches cleanly on lightweight Linux desktops out of the box.
  - **Alerts**: Confirmation sheets wrap long messages cleanly.
- **Import & Scrolling**
  - **Markdown import**: Keeps code blocks intact and imports prose articles cleanly as paragraphs.
  - **Scrolling**: Editing text or folding deep trees keeps scrollbar sizing steady.

## [1.1.0-rc.2] - 2026-11-28

### Fixed

- **iCloud**
  - **App Store build**: Enabled the production iCloud setup required by App Store Connect.

## [1.1.0-rc.1] - 2026-11-28

### Added

- **Desktop & Sync**
  - **System tray**: Hide to tray on close for Windows and Linux.
  - **Self-hosted sync**: Multi-device sync with conflict copies and cloud status indicator.
  - **iCloud sync**: Built-in private iCloud sync for Mac App Store builds (macOS 14+).
- **Browser**
  - **Web preview**: Run Flowie offline in a browser with sync support when served alongside `flowie-server`.

### Changed

- **Sync & Storage**
  - **Status UI**: Simplified Settings → Sync status box and top bar indicator.
  - **Data upgrade**: One-time outline upgrade with automatic backup before enabling sync.
- **Markdown**
  - **Code export**: Preserves code blocks cleanly on export and copy.

### Fixed

- **Import & Scrolling**
  - **Markdown import**: Keeps code blocks and prose paragraphs accurate on import.
  - **Scrolling**: Fixed scrollbar height alignment across edits and deep folds.

## [1.0.1] - 2026-11-26

**Upgrading from a release candidate?** Export your outline as OPML or as a `.flowie` share package before updating, then import it into 1.0.1: a database from a candidate is kept aside as `flowie.sqlite.old-<timestamp>`, not upgraded. From 1.0.0 on, updates upgrade the database in place after backing it up.

### Added

- **Settings & Navigation**
  - **Shortcut search**: Search shortcuts by name (English too) or keystroke in Settings → Shortcuts.
  - **Jump top/bottom**: `⌘⌥↑` / `⌘⌥↓` (`Ctrl+Home` / `Ctrl+End`) scroll straight to the top or bottom of a page.
  - **Content width**: Narrow, Medium, or Full reading width in Settings → Appearance or `⌃⌘W` (`Alt+W`).
- **Editor**
  - **Chinese `/` trigger**: Typing `、` at the start of a word also opens the slash menu.

### Changed

- **UI**
  - **Appearance groups**: Grouped Settings → Appearance into Theme & Accent, Width, and Language.
  - **Top bar fade**: Rows fade smoothly under the top bar instead of clipping sharply.

### Fixed

- **Performance & Memory**
  - **Smooth folding**: Expanding or collapsing large subtrees no longer stutters or jumps to a far-away cursor.
  - **Accurate scrollbar**: Scrollbar thumb size and dragging reach the end cleanly without jumping.
  - **Leaner undo**: Multi-step undo uses far less memory on large imports.
  - **Trash reclaim**: Permanently deleting items or emptying Trash shrinks file size on disk.
- **Editor & Search**
  - **Scroll on Enter**: Adding a bullet at the bottom edge scrolls it into view.
  - **Paragraphs & code**: Enter in paragraphs keeps paragraph style; multi-line code paste stays code.
  - **Filtered copy**: Copying during a search copies only visible rows, and deleting hidden children reports the total count.
  - **Markdown headings**: Multi-level headings and blank-line paragraphs import with accurate outline structure.

## [1.0.0] - 2026-11-26

**Upgrading from a release candidate?** Export your outline as OPML or as a `.flowie` share package before updating, then import it into 1.0. Flowie preserves the old database as `flowie.sqlite.old-<timestamp>` and keeps its images beside it. Do not rename the old database over the new one.

### Added

- **Linux**
  - **Window chrome**: Native title bar support across desktops, draggable menu-bar title on GNOME Wayland, and `FLOWIE_X11=1` fallback.
  - **Linux builds**: Preview x86_64 AppImage and tar.gz bundles with desktop entry and `.flowie` association.

### Changed

- **Platforms & Journal**
  - **Platform tiers**: macOS is the primary release; Windows x64 and Linux x86_64 are previews.
  - **Stable Journal**: Today and calendar pages stay reliably linked even when renamed or restored.
- **Trash & Storage**
  - **Unified Trash**: Restoring a parent restores nested deleted items, deleting forever prompts once, and 30-day-old Trash items clear automatically.
  - **Safe upgrades**: Automatic backups before future upgrades, preserving earlier candidate files separately.

### Fixed

- **Desktop & Storage**
  - **Windows launch**: Windows packages run out of the box without extra installs.
  - **Open errors**: Unreadable or newer-version files never silently start empty—a clear banner protects the file on disk.
  - **File dialog hints**: Clear error prompts when a Linux desktop lacks a file picker.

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

[Unreleased]: https://github.com/wesleyel/flowie/compare/v1.3.1-rc.1...HEAD
[1.3.1-rc.1]: https://github.com/wesleyel/flowie/compare/v1.3.0...v1.3.1-rc.1
[1.3.0-rc.1]: https://github.com/wesleyel/flowie/compare/v1.2.3...v1.3.0-rc.1
[1.2.3]: https://github.com/wesleyel/flowie/compare/v1.2.2...v1.2.3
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
