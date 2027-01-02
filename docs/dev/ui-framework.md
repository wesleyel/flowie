# UI Framework: Themes, Type and Controls

Paper keeps the outline on one continuous page. Give titles weight and space, let guides carry the hierarchy, and keep the sidebar and source labels quieter than the text. Reserve elevation for controls that float over the page.

The design borrows the layering of [gpuikit](https://github.com/iamnbutler/gpuikit): tokens below components, a theme as data. Components read a `Copy` value with `cx.theme()`. Prefer `RenderOnce` for presentation; the app owns the document, settings, commands and navigation.

## Layers

| Layer | Source | Responsibility |
|---|---|---|
| Tokens | [Colors](../../crates/flowie-ui/src/ui/theme/color.rs), [typography](../../crates/flowie-ui/src/ui/theme/typography.rs), [metrics](../../crates/flowie-ui/src/ui/theme/metrics.rs) | Derive colors, type scales, radii, control sizes and shadows. |
| Theme | [Registry](../../crates/flowie-ui/src/ui/theme/registry.rs), [Theme](../../crates/flowie-ui/src/ui/theme/mod.rs) | Resolve user choices against theme files; expose the result through `ActiveTheme`. |
| Config | [UI values](../../crates/flowie-ui/src/config/mod.rs), [AppConfig](../../crates/flowie-app/src/config.rs) | The UI defines types such as `FontConfig` and `ContentWidth`. The app persists them and chooses the active theme. |
| Components | [flowie-ui](../../crates/flowie-ui/src/components/mod.rs) | Render the supplied data and report intent. Reuse existing tokens before adding a new one. |

**Follow a click across the boundary.** The [app menu adapter](../../crates/flowie-app/src/shell/menu_bar.rs) projects the open menu into rows and keeps the action targets. The [menu bar](../../crates/flowie-ui/src/components/menu/bar.rs) returns `MenuIntent::Pick(token)`. Resolve that token against the snapshot that produced the click, even if the menu has since closed. Do not give components a database handle or a document session. The [UI](../../crates/flowie-ui/tests/layering_constraints.rs) and [app](../../crates/flowie-app/tests/layering.rs) tests enforce the [dependency rules](workspace.md).

## Colors

`color.rs` declares every token once, with its derivation, in the `color_tokens!` macro. A theme sets only the tokens it cares about; the rest derive, in order, from the ones before.

1. **Primitives**: `bg`, `text`, `accent`, `on_accent`, `warm`, and the palette hues `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `gray`.
2. **Semantic**:
   - Surfaces: `elevated`, `input_bg`, `sidebar_bg`, `code_bg`, `control_fill`, `control_selected`, `scrim`.
   - Text: `muted`, `faint`, `link`, `caret`, `marker`, `danger`.
   - Lines: `border`, `divider`.
   - States: `hover`, `pressed`, `selection`, `row_selected`, `editing_bg`, `focus`.
3. **Outline**: `bullet`, `bullet_ring`, `guide`, `tag`, `tag_bg`, `link_bg`, `mention`, `mention_bg`, `quote_bar`, `date`, `date_bg`, `date_overdue_bg`, `star`, `mark`, `search_hit`.

Semantic tokens are mostly `text` laid over `bg` at a fixed strength, so a theme that only picks `bg`, `text` and `accent` still gets coherent borders, hover states and selections.

**Accent.** The accent setting (Blue, Purple, …) retints every token derived from `accent` (link, caret, selection, focus ring, …) unless the theme pinned that token itself. An empty setting, shown as **Theme**, keeps the theme's own accent.

## Typography

There are four font roles:

| Role | Used for | Default |
|---|---|---|
| `ui` | Menus, sidebar, settings, dialogs | The platform UI font |
| `content` | Outline body bullets and notes | The platform UI font |
| `heading` | Page titles and outline headings (H1–H3), in bold | The `content` font |
| `mono` | Code blocks and inline code | The platform monospace font |

A user setting overrides the theme, which overrides the default. Defaults use only fonts the machine already has, and Chinese comes from the system's own fallback (PingFang SC, Microsoft YaHei):

| Platform | Text | Code |
|---|---|---|
| macOS, iOS | San Francisco | San Francisco Mono |
| Windows | The system's icon-title font (Segoe UI, or Microsoft YaHei UI in Chinese) | Consolas |
| Linux | The first installed family in [`linux_fonts`](../../crates/flowie-ui/src/ui/theme/typography.rs) | Likewise |
| Web | IBM Plex Sans (bundled) | Liberation Mono (bundled) |

Linux needs that list because GPUI matches family names exactly there: aliases such as `monospace` find nothing and fall back to one regular face. Family names are interned to keep `Theme` copyable. iOS has no font pickers except the heading face (`HeadingFace`: system, serif or rounded).

On Web, use the [bundled fonts](../../web/src/fonts.ts). Plex bold is available at startup; italics and Liberation Mono arrive later. The [font picker](../../crates/flowie-app/src/settings/appearance.rs) refreshes its list and preserves the highlighted family by name rather than index. The list reflects registered fonts, not every font installed on the device.

Sizes come from two bases, and everything else is a ratio of one of them:

- **Interface size** (`fonts.ui_size`, 11–18 px, default 13): `theme.font_size` (`xs`, `caption`, `sub`, `body`, `heading`, `title`, `display`), control heights, icon glyphs and `ui_scale`. The root also sets the rem size to `16px × ui_scale`, so rem-based spacing follows.
- **Outline size** (`fonts.content_size`, 12–24 px, default 15): `theme.content` holds size, line height and top padding for body text, notes, H1–H3, code and the page title. [Height prediction](../../crates/flowie-app/src/outline/node_page/heights.rs) must measure the same family, line spacing and usable width as the painted row.

At the default outline size, body text is 15/24 px and notes are 13/20 px (size/line height). H1, H2 and H3 use 22/32, 18.5/28 and 16.5/26 px, with 8, 6 and 4 px above the line. The page title is 26/34 px. Use [`OutlineGrid`](../../crates/flowie-ui/src/components/outline/mod.rs) for guides, text and drag targets: the side padding is 20 px, the marker scales with type, and the 24 px indent can tighten to 18 px before visible depth is capped.

## Metrics

- **Radii**: `sm`, `md`, `lg`, `xl` are 5/7/10/13 px in [Flowie Light](../../crates/flowie-ui/themes/flowie-light.json) and [Flowie Dark](../../crates/flowie-ui/themes/flowie-dark.json); the base defaults are 4/6/10/12. `Radii::inner(r)` gives the radius of something nested one step inside.
- **Controls**: `ControlSize::{Small, Medium, Large}` is 20/24/28 px at the default interface size and scales with it. `Button` and `IconButton` take `.control_size(…)`.
- **Elevation**: [`Surface`](../../crates/flowie-ui/src/ui/styled.rs) keeps cards bordered and code blocks flat. A compact flyout (`Surface::Overlay`), [`Popover` and `Sheet`](../../crates/flowie-ui/src/components/surface.rs) share a 1 px edge. Their radii step from `md` to `lg` to `xl`; shadows deepen with each level and use different opacity in dark mode. Keep these paint choices independent of hit targets.
- **Content width & side gutter**: `theme.content_width` holds the default reading-column width (`DEFAULT_CONTENT_WIDTH`, 960 px), used by `ContentWidth::Medium`. `theme.content_gutter` holds the minimum desktop side gutter (`DEFAULT_CONTENT_GUTTER`, 28 px at 13 px UI, scaled with `ui_scale`), easing down to `COMPACT_CONTENT_GUTTER` (12 px) in narrow windows via `theme.content_column(available_w, max_width)` so Narrow, Medium, and Full columns never sit flush against the sidebar or window edge.
- **Focus**: a [text field](../../crates/flowie-ui/src/components/text_field.rs) can use an accent edge. An outline row never gets a focus box. In both appearances, `outline_row_underlay` spans the reading column, including the indent. Selection and context-menu targets use `row_selected`; editing uses the softer `editing_bg`, hover the faintest wash.

## Reading and editing

- **Navigation.** [PageHost](../../crates/flowie-app/src/shell/page_host.rs) shares the [top bar](../../crates/flowie-ui/src/components/page_chrome.rs) and rail space. Settings supplies its own sections; the outline, Trash and What's New use the [outline sidebar](../../crates/flowie-app/src/shell/outline_sidebar.rs). Its expansion state is local: opening a branch in the rail must not fold the document or create undo history.
- **Source labels.** [Inline queries](../../crates/flowie-app/src/outline/node_page/rows.rs) group only adjacent results with the same parent ID on one page. The [margin](../../crates/flowie-ui/src/components/outline/rows.rs) shows the label once, then a short vertical line. Hover still reveals the source. A new page or a different parent restores the label, even if the names match.
- **Selection.** An edited row shows the syntax touching a resting caret as typed ([`Edit::reveal`](../../crates/flowie-app/src/outline/node_page/mod.rs), [`Span::is_revealed_by`](../../crates/outlinemd/src/markup.rs)) and folds the rest; link addresses stay folded. What shows holds still while the mouse is down, a selection grows or text is composed, so nothing moves under the pointer. The [format toolbar](../../crates/flowie-ui/src/components/outline/selection_toolbar.rs) sits above the selection, flips below or hides rather than covering it. [Dismissal](../../crates/flowie-app/src/outline/node_page/selection_toolbar.rs) preserves editor focus and selection. Never apply a stale click to an IME composition.
- **Cards of a line.** What the text hides (an address, a page, a month) shows in a [card](../../crates/flowie-ui/src/components/outline/capsule.rs) that looks like the completion list and never repeats the text. [`capsule.rs`](../../crates/flowie-app/src/outline/node_page/capsule.rs) keeps two of them apart: the card a click shows leaves the caret in the text and goes as soon as the text changes or the caret leaves; the card being edited has the keyboard, follows its line while scrolling and holds a draft that can't be written. One turns into the other without moving. All of them, formula results included, place themselves with `LineAnchor`.
- **Math.** A formula is edited as text in its row; [`math.rs`](../../crates/flowie-app/src/outline/node_page/math.rs) owns `$`, Enter and Tab inside it. An inline result floats in a [card](../../crates/flowie-ui/src/components/outline/math_preview.rs) that never moves rows: it clears the whole bullet, starts at the first source character, centers the formula's ink, and keeps its side while the formula grows. A display result stays in the page under its source. Say why a formula is wrong only after typing pauses.
- **The same on iOS.** The rules come from Rust ([`edited_markup`, `formula_key`, `inline_item_at`](../../crates/flowie-doc/src/api/text.rs)); [`LineCard.swift`](../../apple/FlowieKit/Sources/FlowieUI/LineCard.swift) draws the cards. A row being edited keeps its stored text, so [`RowLayoutManager`](../../apple/FlowieKit/Sources/FlowieUI/RowText.swift) gives hidden syntax the width that leaves the words where they are at rest: starting to edit must not rewrap a line.
- **Keyboard.** In [reading menus](../../crates/flowie-ui/src/components/menu/reading.rs), arrows follow rows and columns; Tab and Shift-Tab cycle through actions. In the [palette](../../crates/flowie-app/src/overlays/palette.rs), Page Up/Down follow the [visible result count](../../crates/flowie-ui/src/components/palette.rs), including after resizing or changing type size.

## Motion

Read [motion tokens](../../crates/flowie-ui/src/ui/anim.rs) rather than hard-coding delays. Check [`prefers_reduced_motion`](../../crates/flowie-ui/src/platform/mod.rs) and snap to the end state when requested. Focus and keyboard handling must work on the first frame. Stop requesting frames when the transition settles.

| Interaction | Timing and constraint |
|---|---|
| [Sidebar](../../crates/flowie-app/src/shell/page_host.rs) | `RAIL_MOTION`: open 220 ms, narrow drawer 235 ms, close 175 ms. Reverse from the current position; avoid rewrapping the outline on each frame. |
| [Palette](../../crates/flowie-app/src/overlays/palette/sheet.rs) | Sample `PRESET` once for the sheet and scrim. The sheet rises 8 px and fades in over 240 ms, ease-in-out. |
| [Settings](../../crates/flowie-app/src/settings/mod.rs) | `TAB`: fade the new form from 82% to full opacity over 175 ms, without moving it. Skip the fade on search input, compact previews, cancellation and state restoration. |
| [Outline navigation](../../crates/flowie-app/src/outline/node_page/navigation.rs) | `ZOOM` 240 ms, `SEARCH` 200 ms. For smooth discrete scroll, `SCROLL_MOTION` uses 115/185/265 ms for wheel/page/jump with cubic ease-out. |

For regressions, separate the duration of a transition from the cost of drawing a frame. See the [CJK scroll comparison](performance.md#cjk-scroll-comparison).

## Theme files

Built-in themes live in `crates/flowie-ui/themes/` and are compiled in. Light (6): Flowie Light, Celadon Eye-Care, Nordic Daylight, Gruvbox Light, Rosé Pine Dawn and High Contrast Light; dark (6): Flowie Dark, Candlelight Eye-Care, Everforest Dark, Catppuccin Mocha, Tokyo Night and High Contrast Dark. Flowie Light and Flowie Dark use the warm Paper palette (warm rice-paper / deep olive-ink surfaces with pine-green accents and warm terracotta dates), Celadon Eye-Care, Candlelight Eye-Care and Everforest Dark provide low-glare eye-care options (`"eye_care": true`), and the high-contrast pair keeps text at WCAG AAA contrast (a test checks it). The palettes' licenses are in `themes/LICENSE-themes` and ship with the App Store notices. A setting that names a theme no longer built in falls back to Flowie Light or Flowie Dark.

A user adds themes to the `themes` array in `settings.json`. On hosts that can reveal local files, **Settings → Appearance → Custom themes → New Theme…** does it for them: it copies the current theme with every field written out (appearance, every color token, every radius and every font; `ThemeRegistry::template`), switches to the copy and opens the file. A shorter entry that changes only a few values looks like this:

```json
{
  "themes": [
    {
      "id": "rose",
      "name": "Rose",
      "extends": "flowie-light",
      "colors": {
        "accent": "#e11d48",
        "bg": "#fff7f8",
        "selection": "accent / 0.2"
      },
      "radius": { "md": 8 },
      "fonts": { "content": "Iowan Old Style" }
    }
  ]
}
```

- `id` is required. `appearance` (`light` or `dark`) is required unless `extends` names a theme to inherit it from.
- `extends` inherits that theme's colors, radii and fonts; the new file's values win.
- A color is `#rrggbb`, `#rrggbbaa`, or a token name with an optional opacity (`"text / 0.5"`), which reads the resolved value of a token earlier in the list.
- A user theme with a built-in theme's `id` replaces it.

Problems (an unknown token, a bad color, a missing `extends` target) skip that entry or value and are listed under the theme pickers in Settings; the file is kept as written. Themes reload when `settings.json` changes on disk.

## Settings

| Key | Meaning |
|---|---|
| `theme` | `system`, `light` or `dark` |
| `light_theme`, `dark_theme` | Theme ids; empty means the built-in default |
| `accent` | An accent name; empty keeps the theme's accent |
| `fonts.ui`, `fonts.content`, `fonts.heading`, `fonts.mono` | Family names; empty means the theme's or platform's (for `heading`, then the content font) |
| `fonts.ui_size`, `fonts.content_size` | Base sizes in px; 0 means the default |
| `themes` | User theme files, as above |

## Settings pages

[SettingsPage](../../crates/flowie-app/src/settings/mod.rs) projects values into [tab props](../../crates/flowie-ui/src/components/settings/tabs.rs), renders the [settings components](../../crates/flowie-ui/src/components/settings.rs) and handles their intents. For example, [About](../../crates/flowie-app/src/settings/about.rs) supplies version and update state; `AboutTabProps` paints them without accessing the updater.

- **Navigation.** Group tabs under Options, Integrations and App. Clicking anywhere on a heading folds its section, and the config remembers it; search ignores folds, and navigating to a tab opens its section. Search matches every word against a tab's name or messages under its key prefix in the UI language or English; Shortcuts also matches command names and keys. Up/Down move through results while search keeps focus. Enter returns focus to the form. In a narrow drawer, Escape cancels the preview and restores the previous tab.
- **Grouping.** Use `settings_tab_body` for a centered column (760 px maximum at the default UI scale), 20 px between groups and 12 px vertical padding on each `SettingRow`. A `SettingsGroup` separates rows with dividers rather than enclosing each setting in a card.
- **Controls.** Use `.stacked()` for wide controls and `SettingRow::untitled()` for a preview or status block. Use `Switch` for toggles and [`Select`](../../crates/flowie-ui/src/components/select.rs) for lists. `SettingsPage` tracks the open picker in its `open_select` field.

To add a setting, add a row to the right group; to add a tab, add it to `nav_sections` with its icon and key prefix, so search covers its text.

## Adding things

- **A color**: add one line to `color_tokens!` in the right group, with its derivation. It becomes settable from theme files automatically.
- **A component**: read sizes from `theme.control` and `theme.font_size`, colors from `theme.colors`, radii from `theme.radius`. Expose `Styled` and, if it has a height, `.control_size(…)`.
- **A built-in theme**: add a JSON file under `crates/flowie-ui/themes/` and list it in `BUILTIN` in `registry.rs`. The registry tests resolve every built-in theme.

## Checking fixed sizes

Some [breadcrumb separators](../../crates/flowie-ui/src/components/outline/header.rs), [footer labels](../../crates/flowie-ui/src/components/outline/footer.rs) and [keycaps](../../crates/flowie-ui/src/components/controls.rs) still use literal dimensions. Check both ends of the type scales before changing them. Keep paint, wrapping and hit testing in step; compare the same outline and selection in both Paper themes.


### Formula fonts

Settings → Editor → Formula font controls only formula typography.
**KaTeX Classic** is the default, and **STIX Two Math (Experimental)** uses a
pinned open-font asset and math layout backend. On Windows, **Cambria Math**
is offered only when Flowie verifies a locally installed compatible face.
Flowie does not distribute or download Cambria Math. Unsupported formulas fall back
as a whole to Classic; raw LaTeX, editor source ranges, and synced documents
are unchanged. This is a per-device preference persisted in desktop settings
and browser localStorage using `math_font` IDs `katex_classic`,
`stix_two_math` and `cambria_math`. Missing or unknown IDs default to Classic.
A saved but unavailable Cambria choice resolves to Classic without rewriting
the preference. Existing interface, content, heading and code fonts are
independent. Desktop family pickers enumerate GPUI's local and registered
fonts; the browser enumerates its registered fonts only, not OS-installed
fonts. Code choices require a resolved regular face with positive, practically
equal printable ASCII advances and nonzero direct glyphs. This is not a
guarantee of uniform Unicode cells: CJK may use double-width cells and
fallback glyphs. A pre-existing unverified code choice is retained, labelled
and resettable; the cached capabilities are refreshed with deferred browser
fonts. Formula choices are limited to supported math layout backends, not
arbitrary installed fonts.

The resolved per-page theme carries the requested choice into rich parsing,
folded and editing rows, math previews, footer snippets and the height map.
Changing the choice invalidates the measured row geometry; the actual resolved
math layout supplies both measurement and paint. Formula rows (including
Classic inline math) are predicted using the same segmented layout as their
rendered geometry instead of measuring literal LaTeX text. Other text stays
on the existing fast predictor; the height map reuses measured/predicted rows
for an unchanged content revision and typography and keeps its idle refinement
budget for large outlines. The live Settings preview uses
the same formula renderer. About includes the bundled STIX font's SIL OFL 1.1
notice, and the Web bundle includes its full license in third-party notices.
