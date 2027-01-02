# Formula typography

Formula fonts change how LaTeX is rendered, not the outline. KaTeX Classic remains
the default; alternative math faces are opt-in in the 1.3.1 release-candidate
source, not a guarantee that an installed Stable version already has the picker.

## Choose a face

| Choice | Available in | Rendering |
|---|---|---|
| **KaTeX Classic** (default) | Desktop, Web, iOS | Existing RaTeX/KaTeX vector layout |
| **STIX Two Math (Experimental)** | Desktop, Web, iOS | Bundled STIX Two Math 2.13 b171 with the experimental OpenType MATH layout |
| **Cambria Math (Windows · installed)** | Native Windows only, when the installed face passes the local capability probe | Experimental layout backend, using the compatible locally installed face |

Open **Settings → Editor → Formula font** on desktop and Web; on iOS open
**Settings → Appearance → Formula Font**. The Settings preview uses the same
renderer as the outline. The 1.3.1-rc.1 release notes named Appearance for the
desktop route; use Editor instead. The iOS route is Appearance.

Flowie does not bundle or download Cambria Math, and does not expose that face
through Apple bindings or Web. STIX is shipped under the
[SIL Open Font License 1.1](../../crates/mathglyph/fonts/OFL-STIX.txt);
[font provenance](../../crates/mathglyph/fonts/STIX-SOURCE.md) records the pin.
These choices are not ordinary system font selectors or code-font choices.

## Compatibility and fallback

- Preferences are local to each installation. The desktop settings file and
  browser localStorage store `math_font` with stable IDs `katex_classic`,
  `stix_two_math`, or `cambria_math`. Classic is omitted on serialization;
  missing or unknown IDs resolve to Classic.
- iOS uses the local UserDefaults key `mathFontChoice`, supporting Classic and
  STIX only. An unknown/Windows-only ID resolves to Classic.
- If a selected face is unavailable or cannot lay out a complete formula,
  render the whole formula with Classic. Do not mix unsupported geometry from
  different math backends. A saved but unavailable Windows choice is retained.
  Tolerant editing still uses the existing error-handling path; not every
  LaTeX construct is supported by the experimental backend.
- Raw LaTeX, source ranges, data and sync formats are unchanged. No migration
  is required to switch fonts. Existing interface, heading, content and code fonts
  remain independent.

## Rendering and verification

The shared [mathglyph](../../crates/mathglyph/README.md) crate exposes
`MathFontChoice`, `layout_with_font`, and `layout_tolerant_with_font`.
`MathLayout::font_choice()` reports the **resolved** face, which may be Classic
after a whole-formula fallback. The optional `experimental-stix` feature
enables the alternative layout; ordinary layout APIs remain Classic.

- **Desktop/Web:** the resolved page theme carries the requested choice into
  folded and editing rows, footer snippets, previews and the height map.
  A change invalidates measured row geometry. Formula rows (including Classic
  inline math) predict height from the same segmented layout used for paint,
  rather than literal LaTeX source. Nonformula rows retain the fast path, idle
  refinement budget, and reusable height-map estimates.
- **iOS:** [FlowieKit](../../apple/FlowieKit/) receives the shared vector scene
  through UniFFI. Its attachment cache distinguishes requested font, resolved
  renderer revision, text size and exact raster scale; changes refresh row
  geometry and active formula previews. The Apple binding exposes two choices
  only. Cambria outlines are not serialized through it.
- **Rasterization:** thin semantic rules at low DPI use the shared mathglyph
  geometry path instead of shifting surrounding layout.

Run the focused math tests from the repository root:

```bash
cargo test --locked -p mathglyph
cargo test --locked -p mathglyph --features experimental-stix
# On macOS, for the generated Swift ABI and local preference checks:
sh scripts/apple/ffi-swift-smoke.sh
sh scripts/apple/package-check.sh
```

The [CI workflow](../../.github/workflows/ci.yml) also checks native desktop
crates and browser integration when relevant; on Windows it probes installed
Cambria or safe fallback and can render a raster-only comparison. Swift smoke
and package checks validate the shared ABI and local preferences, not a physical
iOS device or the full UIKit interaction. Validate wrapping, active editing,
baseline alignment and attachment refresh on a simulator/device before
claiming that behavior is fully tested there.

See [STIX prototype notes](../../crates/mathglyph/STIX-PROTOTYPE.md) for the
math coverage, provenance, example, and known limitations. See
[UI framework](ui-framework.md) for typography and layout rules.
