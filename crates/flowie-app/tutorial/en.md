<!-- Outline MD — bullets end with […] tag blocks; see crates/outlinemd/SPEC.md. Shortcut and day: placeholders are filled on insertion; bare template variables stay literal. -->
- Flowie tutorial — start here  [id:tutorial, star]
  Four parts: "Quick start" takes five minutes; "Interactive labs" gives you live playgrounds to click and edit; "Example setups" are ready-made workflows to zoom into; "Reference & full documentation" stays separate for look-ups. Bullets with an arrow are folded ({{key:expand}} to open). Delete this page when you're done — Help → Flowie Tutorial brings it back.
  - # Quick start
    - [ ] Click the end of this line and press Enter to add a bullet; Tab indents, Shift-Tab outdents
    - [ ] Press {{key:note}} to add a note under a bullet (Shift-Enter for a new line; {{key:note}} again returns)
      Like this note. Notes hold longer context; pressing Enter on an empty last line starts the next bullet.
    - [ ] Press {{key:complete}} to tick off a to-do; press {{key:collapse}} / {{key:expand}} to fold or unfold ({{key:level-1}}–{{key:level-3}} folds by depth)
      In Outline, choose “Show one more level” to open the next layer of folded branches or “Show one fewer level” to hide the deepest layer. An open bullet near the top of a page shows how many to-dos below it are done; a folded one shows how many children it holds, and clicking that number opens it.
    - [ ] Click a bullet's dot (or press {{key:zoom-in}}) to zoom in — every bullet is a page; press {{key:zoom-out}} or click the top path to go back  [id:zoom]
    - [ ] Type / at a bullet's start for headings, to-dos, math, inline search, and templates; press {{key:jump}} to jump (or create a page), {{key:find}} to search, {{key:command-palette}} for all commands
    - Everything saves automatically on this device; undo anything with {{key:undo}} ({{key:today}} opens today's journal, {{key:sidebar}} toggles the sidebar, where clicking Starred or Outline folds that section and the buttons beside Outline expand or collapse every level)
  - # Interactive labs
    Try editing, ticking, folding, and clicking directly inside each lab below.
    - ## Lab 1: Live inline search (/query)
      - Type /query inside any bullet to embed live search results right where you write. Click the query chip below to edit its filter (try changing it to #demo), check off a to-do in place, or flip pages when results exceed 20 items:
      - {{query is:todo is:open}}
      - Practice tasks to filter, tag, or tick off:
        - [ ] Order coffee beans #demo @alex {{day:today}}
        - [ ] Review release checklist #demo
      - Tip: click the Search & Jump box in the sidebar (or press {{key:jump}}), type a query, and click the star to save it — saved searches appear under Starred in the sidebar (`is:todo is:open` is already saved there) and re-run across the whole outline when clicked.
    - ## Lab 2: Reusable templates (/)
      - Turn any bullet and its children into a template: right-click "Daily standup template" below → Save as Template, then type / on a blank bullet to insert a copy with live dates
      - Open /templates (or Outline → Manage Templates…) to jump to source templates, set custom names and /abbreviations (like /standup), or search `is:template` to list all templates
      - Daily standup template — right-click me → Save as Template  [collapsed]
        - {{date}} ({{weekday}}) · started {{time}} · logged {{datetime}} · next check {{tomorrow}}
        - Yesterday's progress
        - Today's focus
          Note: keep this short and actionable.
        - Blockers #standup
    - ## Lab 3: Links, backlinks & live mirrors  [collapsed]
      - Click [Quick start: zooming](flowie:@zoom) from view mode to jump there — this bullet appears at the bottom of that page under Backlinks
      - Open a flowie://node/ link on desktop to jump to a bullet. Add ?expand=all for the whole branch or ?expand=none for direct children. Your saved folds stay the same.
      - Type `[[` (or /link) to link to any bullet
        - Inline capsules (links, #tags, @mentions and dates) stay styled while editing — click one (or press F2 / Enter inside it) to edit it in the popover below ({{mod:alt}}-click selects it instead)
        - Renaming a #tag in the popover renames it everywhere (including nested #parent/child subtags)
        - Group tags into hierarchies with `/` (such as #work/design): clicking or searching #work matches all of its subtags too
      - Live mirrors (/mirror) show the same bullet in multiple places — try editing either line below:
        - I'm the original — edit me and watch the copy update  [id:mirror]
        -  [mirror:mirror]
    - ## Lab 4: Rich formatting, math, blocks & images  [collapsed]
      - Styled text stays rendered while you click, select, and edit: **bold** ({{key:bold}}), *italic* ({{key:italic}}), ~~strike~~ ({{key:strikethrough}}), `code` ({{key:code}}), ==highlight== ({{key:highlight}}), and {red}red{/} {orange}orange{/} {yellow}yellow{/} {green}green{/} {blue}blue{/} {purple}purple{/} {gray}gray{/}
      - Press a format key before typing to style what comes next, and press it again to stop. A small foot on the caret means the next letter takes the style beside it
      - Press {{key:format-bar}} for the format bar, then 1–7 for a text color, 0 for none, ⌫ to clear the formatting or Enter for the last color
      - Native LaTeX math: formulas render live in place inside the bullet as atomic capsules — type `$` (or a second `$` for display math), click $e^{i\pi}+1=0$ or the display formula below, or drag-select a formula to edit LaTeX in the compact bar right below it (Tab jumps between brackets) while seeing it update live with a subtle outline. Press Enter to confirm and continue typing right after the capsule, or right-click to copy or convert to plain text (escaped `\$` and prices like `$5` stay literal):
        - $$\int_0^1 x^2\,dx = \frac{1}{3}$$
      - Block types (try / at a bullet's start):
        - Plain paragraph without a bullet dot  [kind:paragraph]
        1. Numbered list item one
        2. Automatically numbered item two
        - > Quote block — press Shift-Enter for another line inside
        - fn main() { println!("Hello, Flowie!"); }  [kind:code]
      - Images: paste or drop an image onto a bullet, or type /image; select the icon below and press Space to preview it, or right-click to edit:
        - Flowie's icon  [image:icon]
  - # Example setups
    Click a bullet's dot to zoom into an example and make it your own.
    - Project hub: Website launch  [collapsed, id:project]
      Goal: ship the new home page this month. Tasks, live query, and meeting notes on one page.
      - ## Tasks
        - [x] Pick typography & color tokens #launch
        - [ ] Ship new home page @sam {{day:tomorrow}}  [id:task]
          - [ ] Hero image & tagline
          - [ ] Mobile layout
        - [ ] Wire analytics #launch
      - ## Live #launch query
        - {{query #launch}}
      - ## Meeting notes
        - {{day:today}} weekly sync — link directly to [Ship new home page](flowie:@task); ==copy freeze Friday==
    - Reading notes: Principles  [collapsed]
      By Ray Dalio. Chapters are bullets; quotes and thoughts sit underneath.
      - ## Quotes
        - > Pain + Reflection = Progress
        - > Distinguish your goals from your desires
      - ## Reflections
        - Write a short review after every mistake #idea
          A /mirror can put an action item into [Website launch](flowie:@project) too; edits stay in sync.
  - # Reference & full documentation
    - ## Quick reference  [collapsed]
      - Navigation & focus: {{key:page-back}} / {{key:page-forward}} history back/forward, {{key:home-page}} go Home, {{key:scroll-top}} / {{key:scroll-bottom}} top/bottom, {{key:typewriter-mode}} Typewriter mode, {{key:reading-mode}} Reading mode
      - Editing & organizing: {{key:move-up}} / {{key:move-down}} move bullets, Esc then Shift-↑/↓ multi-select, {{key:move-to}} move to page, {{key:duplicate}} duplicate subtree, {{key:copy-plain}} copy plain text, {{key:redo}} redo, {{key:delete-bullet}} Trash (kept 30 days in File → Trash)
      - Outline text: use {{key:outline-text-increase}}, {{key:outline-text-decrease}}, or {{key:outline-text-reset}} without leaving the bullet you are editing.
      - Quick Capture, Theme & Settings: {{global-capture}} opens Quick Capture anywhere on desktop; {{key:toggle-theme}} toggles light/dark mode; {{key:settings}} opens Settings (language, themes, fonts, sidebar illustration, width, shortcuts, sync, MCP)
      - In Settings, open the section picker on narrow screens. In settings search, use ↑ / ↓ to browse matches and Enter to open a section.
      - Search operators: "exact phrase", -exclude, #tag, @person, is:todo, is:open, is:done, is:heading, is:quote, is:code, is:template, has:note, has:image, is:new, changed:7d, date:today, before:2026-12-31, after:today
      - Template placeholders: `{{date}}` / `{{today}}`, `{{tomorrow}}`, `{{time}}`, `{{datetime}}`, `{{weekday}}`
    - ## Full documentation on flowie.org
      - [Documentation overview](https://flowie.org/docs/) — complete guide index and full-text search
      - [Using Flowie](https://flowie.org/guide/usage/) — markup, math, search, OPML / Markdown / .flowie import & export, and local data paths
      - [Shortcuts & syntax cheat sheet](https://flowie.org/guide/cheatsheet/) — all shortcuts across platforms, / commands, and search filters
      - [Sync & self-hosting](https://flowie.org/guide/sync/) — iCloud sync and self-hosted Docker flowie-server
      - [AI assistants (MCP)](https://flowie.org/guide/mcp/) — connect Claude Code, Claude Desktop, or Cursor with one-step undo, outline image reading, and custom instructions in Settings → Agent
        - Ask your assistant to use read to find bullets and include their links. Group edits in one write so you can undo them together.
