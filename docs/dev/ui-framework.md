# UI Framework: Themes, Type and Controls

Flowie's interface is built from a small design system in `flowie-ui`. Everything that decides how the app looks (colors, fonts, sizes, corner radii, control heights, shadows) comes from one value, `Theme`, which components read with `cx.theme()`. The user's choices in **Settings → Appearance** and the theme files in the registry produce that value; nothing else does.

The design borrows the layering of [gpuikit](https://github.com/iamnbutler/gpuikit) (tokens below components, a theme as data) and keeps Flowie's own rules: a `Copy` theme read by value, no global mutable style, and every component a stateless `RenderOnce` unless it owns input.

## Layers

| Layer | Module (`crates/flowie-ui/src/`) | Holds |
|---|---|---|
| Tokens | `ui/theme/color.rs`, `typography.rs`, `metrics.rs` | Named colors and how each is derived; font roles and size scales; radii, control sizes, elevations |
| Themes | `ui/theme/registry.rs`, `themes/*.json` | Built-in and user themes as data; resolving user choices into a `Theme` |
| Theme | `ui/theme/mod.rs` | The resolved `Theme` and the `ActiveTheme` accessor |
| Components | `components/` | Buttons, fields, lists, steppers, theme cards… built only from tokens |
| Config | `config/mod.rs` | The settings that feed the registry (`light_theme`, `dark_theme`, `accent`, `fonts`, `themes`) |

A component never names a hex color, a font family or a pixel height that the theme already defines. If it needs a new kind of value, add a token.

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
| `heading` | Page titles and outline headings (H1–H3) | Georgia + CJK Song serif fallback |
| `mono` | Code blocks and inline code | The platform monospace font |

A family is picked in this order: the user's setting, then the theme's suggestion (`fonts` in its file), then the platform default. Family names are interned to `&'static str`, so `Theme` stays `Copy`.

Sizes come from two bases, and everything else is a ratio of one of them:

- **Interface size** (`fonts.ui_size`, 11–18 px, default 13): `theme.font_size` (`xs`, `caption`, `sub`, `body`, `heading`, `title`, `display`), control heights, icon glyphs and `ui_scale`. The root also sets the rem size to `16px × ui_scale`, so rem-based spacing follows.
- **Outline size** (`fonts.content_size`, 12–24 px, default 15): `theme.content` holds size, line height and top padding for body text, notes, H1–H3, code and the page title. Row height prediction (`pages/node_page/heights.rs`) measures with the same metrics and families, so scrolling stays exact at any size.

Indentation (`INDENT`) and page padding (`PAD_X`) stay fixed so the outline's structure doesn't shift when text grows. The marker column, bullet and checkbox sizes follow the outline type scale; painting, measured text width and image sizing all reserve the same marker width.

## Metrics

- **Radii**: `sm`, `md`, `lg`, `xl` (4/6/10/12 by default), set per theme. `Radii::inner(r)` gives the radius of something nested one step inside.
- **Controls**: `ControlSize::{Small, Medium, Large}` is 20/24/28 px at the default interface size and scales with it. `Button` and `IconButton` take `.control_size(…)`.
- **Elevation**: `Flat`, `Raised`, `Overlay`, read through `theme.shadow(e)`. `Surface::{Card, Overlay, Code}` with `.surface(&theme, kind)` applies background, border, radius and shadow together.
- **Content width & side gutter**: `theme.content_width` holds the default reading-column width (`DEFAULT_CONTENT_WIDTH`, 960 px), used by `ContentWidth::Medium`. `theme.content_gutter` holds the minimum desktop side gutter (`DEFAULT_CONTENT_GUTTER`, 28 px at 13 px UI, scaled with `ui_scale`), easing down to `COMPACT_CONTENT_GUTTER` (12 px) in narrow windows via `theme.content_column(available_w, max_width)` so Narrow, Medium, and Full columns never sit flush against the sidebar or window edge.
- **Focus**: `theme.focus_ring()` is the one focus outline.

## Theme files

Built-in themes live in `crates/flowie-ui/themes/` and are compiled in. Light (6): Flowie Light, Celadon Eye-Care, Nordic Daylight, Gruvbox Light, Rosé Pine Dawn and High Contrast Light; dark (6): Flowie Dark, Candlelight Eye-Care, Everforest Dark, Catppuccin Mocha, Tokyo Night and High Contrast Dark. Flowie Light and Flowie Dark use the warm Paper palette (warm rice-paper / deep olive-ink surfaces with pine-green accents and warm terracotta dates), Celadon Eye-Care, Candlelight Eye-Care and Everforest Dark provide low-glare eye-care options (`"eye_care": true`), and the high-contrast pair keeps text at WCAG AAA contrast (a test checks it). The palettes' licenses are in `themes/LICENSE-themes` and ship with the App Store notices. A setting that names a theme no longer built in falls back to Flowie Light or Flowie Dark.

A user adds themes to the `themes` array in `settings.json`. **Settings → Appearance → Custom themes → New Theme…** does it for them: it copies the current theme with every field written out (appearance, every color token, every radius and every font; `ThemeRegistry::template`), switches to the copy and opens the file. A shorter entry that changes only a few values looks like this:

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
| `fonts.ui`, `fonts.content`, `fonts.mono` | Family names; empty means the theme's or platform's |
| `fonts.ui_size`, `fonts.content_size` | Base sizes in px; 0 means the default |
| `themes` | User theme files, as above |

## Settings pages

The Settings page (`crates/flowie-app/src/settings/`) is built from the components in `components/settings.rs`:

- The sidebar is a search field, then `NavSection` category labels (Options, Integrations), each over its `NavItem`s. The search filters the tabs: a tab matches when its name, or any message under its key prefix (`settings.<tab>.`) in the UI language or English, contains every word of the query. Shortcuts also match by command name and key. While the search field has focus, the arrow keys preview matching sections and Enter returns focus to the page. Narrow windows replace the sidebar with a full-width section picker, so the active form and navigation never fight for width. The picker uses neutral chrome; the accent stays with values and focus.
- A tab is a column of `SettingsGroup` cards (`SettingsPage::tab_body`). A group has an optional title, a description above the card and a footer below it, and draws a divider between its rows.
- A `SettingRow` has a title and description on the left and its control on the right; `.stacked()` puts a wide control (a theme gallery, a code block, a text field) under the text (rows also stack automatically on small screens), and `SettingRow::untitled()` holds a preview or status block. On/off settings use a `Switch`, and a choice from a list uses a `Select` (`components/select.rs`): a button naming the current choice that opens a floating list, with color swatches, per-row fonts or a search field when needed. `SettingsPage::select` wires one to the page's `open_select` state.

To add a setting, add a row to the right group; to add a tab, add it to `nav_sections` with its icon and key prefix, so search covers its text.

## Adding things

- **A color**: add one line to `color_tokens!` in the right group, with its derivation. It becomes settable from theme files automatically.
- **A component**: read sizes from `theme.control` and `theme.font_size`, colors from `theme.colors`, radii from `theme.radius`. Expose `Styled` and, if it has a height, `.control_size(…)`.
- **A built-in theme**: add a JSON file under `crates/flowie-ui/themes/` and list it in `BUILTIN` in `registry.rs`. The registry tests resolve every built-in theme.

## Not yet migrated

A few places still use literal pixel sizes and don't follow the interface size yet, though they read colors and radii from the theme:

- the outline's breadcrumb and footer (`pages/node_page/header.rs`, `footer.rs`, `rows.rs`);
- image captions and the image preview (`pages/node_page/images.rs`, `overlays/image_preview.rs`);
- the About page, the prompt dialog and keyboard shortcut glyphs (`flowie-settings/src/about.rs`, `components/prompt.rs`, `components/controls.rs`);
- toast offsets (`components/toast.rs`).
