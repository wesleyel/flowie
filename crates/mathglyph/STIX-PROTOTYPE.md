# Flowie STIX Two Math experimental backend

**Status: opt-in experimental font choices; default remains KaTeX Classic.
Not a claim of complete TeX coverage or release/device readiness.** Based on Flowie
`5d59de9d5cc7709b88e9404dbc7057c53243e8b2` (#78 already merged) and its locked
RaTeX fork `47615297837ee64322a14f3f0dfea99ace377627`. This adds a local
rendering preference, not a notebook/source-format change, font sync or
new system-font installation.

## Why this is an actual prototype

- Existing RaTeX parser/AST and atom spacing tables, production
  `mathglyph::MathLayout`/em-space `DisplayItem` format. No separate LaTeX
  parser, browser, Typst runtime, or guessed replacement of KaTeX outlines.
- Feature flag `experimental-stix`; default `layout()`, `layout_tolerant()`
  remain Classic. `MathFontChoice` persists IDs `katex_classic` (default)
  and `stix_two_math` (experimental); unavailable/unknown choices resolve
  to Classic. `layout_with_font` and `layout_tolerant_with_font` dispatch
  consistently; `layout_stix` returns an explicit reason when
  an entire formula falls back to KaTeX. `layout_stix_tolerant` delegates
  malformed source to existing RaTeX repair and diagnostic behavior; stable
  STIX and KaTeX caches are separate. Malformed probes do not enter the stable
  STIX cache.
- Actual STIX `cmap`, glyph advance and ink bounding boxes, math constants
  (rule thickness, gaps, axis, scripts, etc.), font-provided italic corrections,
  same-height MATH kern pairs, `ssty` glyph substitutions (single/alternate),
  pinned GSUB dotless/flattened accents, horizontal accent variants,
  actual vertical size variants and connector assemblies. Real glyph-index
  address rather than a Unicode assumption for unencoded assembly glyphs.
  The pinned face is parsed once; bounds/cache caps are maintained. The old
  KaTeX codepoint-only outline API still resolves only KaTeX faces.
- Shared vector glyph path resolution in GPUI and FFI scene conversion; GPUI
  experimental example passes precomputed STIX scenes into the production
  `MathElement` paint path. FFI does not reinterpret a failed STIX glyph
  index as a Unicode character. The font is embedded once in the Rust
  feature used by desktop/Web and FFI. Existing host APIs continue to
  select Classic; explicitly font-aware APIs report resolved identity.
  Native rendering and end-to-end interaction still need platform QA.
- `#78` thin semantic-rule snapping is retained: `Line` uses existing
  rule raster span; radical bars are un-snapped rectangles to maintain
  connection with the radical glyph.

## Integral refinement after review

The first STIX proof made integral side limits look noticeably detached.
Measured STIX display integral: advance 1.032 em; rightmost ink 0.957 em;
italic correction +0.540 em; no per-glyph MATH kern. Inline integral: advance
0.684 em, italic correction +0.230 em. Applying the ordinary-character
superscript offset to an operator whose advance already contains the slant
placed upper and lower bounds too far right.

For the slanted integral family (U+222B–U+2233), **side** scripts now use the
full advance for the upper bound and advance minus italic correction for the
lower bound. This follows the optical convention used by the existing
RaTeX/KaTeX integral positions, XeTeX and LuaTeX; it is not a global script
offset or synthetic glyph modification. The actual font contour's rightmost
ink within the script's vertical band conservatively constrains the shift
for tall/compound bounds; minimum clearance uses the MATH SpaceAfterScript
metric. Both upper and lower vertical placement still uses STIX MATH
extended-shape constants. Explicit `\limits` remains a stacked layout with
half-correction slant and MATH minimum distances from the base ink edges;
`\nolimits` remains side scripts. `\smallint` uses the small glyph. For
nested integral script alternates missing italic correction, fall back rather
than invent offsets.

Measured coordinates relative to the integral glyph origin (em):
| | KaTeX | STIX before | STIX refined |
| --- | --- | --- | --- |
| Inline upper | .667 | .914 | .684 |
| Inline lower | .472 | .684 | .454 |
| Display upper | 1.000 | 1.572 | 1.032 |
| Display lower | .556 | 1.032 | .492 |

`\int_0^1 x^2\,dx` display width reduced from 4.392 em to 3.852 em
(KaTeX 3.797 em). The font is still taller/slanted differently than KaTeX;
the user's preference remains the final visual gate.

Primary technical references:
- [OpenType MATH specification](https://learn.microsoft.com/en-us/typography/opentype/spec/math)
- [STIX issue #305: integral italic corrections](https://github.com/stipub/stixfonts/issues/305)
- [STIX issue #296: nested integral variants](https://github.com/stipub/stixfonts/issues/296)
- [Libertinus issue #447: slanted-integral layout conventions](https://github.com/alerque/libertinus/issues/447)

## Font provenance

See [fonts/STIX-SOURCE.md](fonts/STIX-SOURCE.md) and [OFL](fonts/OFL-STIX.txt).
Unmodified official OTF release: 838,652 bytes. SHA-256:
`3a5f3f26f40d5698b3c62dd085d48d6663696a3f80825aab8b553d5097518e8c`.
Font retains all 6,760 glyphs and MATH data. No Cambria Math asset is
distributed. No font subsetting.

## Reproduce

Native GPUI side-by-side example (desktop with existing GPUI prerequisites):
```sh
cargo run -p mathglyph --example stix_demo --features gpui,experimental-stix
```

Headless actual mathglyph scenes to SVG and then raster:
```sh
cargo run -p mathglyph --example stix_proof --features experimental-stix -- proof.svg 1
inkscape proof.svg --export-type=png --export-filename=proof-dpr1.png --export-dpi=96
cargo run -p mathglyph --example stix_proof --features experimental-stix -- integrals integral.svg 2 refined
inkscape integral.svg --export-type=png --export-filename=integral-dpr2.png --export-dpi=192
cargo test -p mathglyph --lib --features experimental-stix
cargo test -p mathglyph --test tolerant_corpus --features experimental-stix
cargo run --release -p mathglyph --example stix_proof --features experimental-stix -- bench
```

The SVG proof renders actual legacy and STIX display items with font outlines
and the same rule raster helper, not the GPUI platform text/glyph atlas. It
does not establish hinting, scrolling, visual parity or CPU/GPU cost on a
real OS. The before/after integral plate records both actual prototype
versions at the same DPR and exact CSS em sizes; no manually edited formulas.

## Supported subset and boundaries

The verified examples cover arithmetic/Greek, blackboard/script/bold Latin,
superscripts/subscripts and nested script sizes, style switches, basic
fractions (text/display), sums and products, single/multiple/contour integrals
with side and stacked limits, square/indexed roots, overlines/underlines,
ordinary matrices and long fences with repeated authentic assembly parts.
Basic Latin unit/text content, normal operator names, math atom classes,
explicit fences, and common accents also use the pinned font metrics.
Unsupported nodes and unusual configurations (e.g. color, rich text/CJK,
emoji, specialized graphics, wide accent assemblies, some accents or
non-ordinary array layouts)
deliberately retain whole-formula KaTeX. Unknown or private-use symbol
mappings are not guessed. `mathscr` is not silently conflated with
`mathcal`. Existing malformed formula recovery remains unchanged.
Complex text shaping, every GSUB feature/assembly, all LaTeX commands,
precise full-text behavior and arbitrary installed system faces are
not implemented. The font choice is experimental and unsupported formulas
remain entirely in Classic, including their original positioning and
recovery diagnostics. No glyph-level mixing or error decorations are added
merely because a choice falls back.

### Updated coverage gates for the font setting

- 62 curated valid everyday examples × inline/display: **124/124 STIX**,
  zero fallback or repair diagnostics (physics/units 54/54, calculus 24/24,
  algebra/matrices 22/22, Greek/accents/statistics 24/24).
- Separate 1,582-formula public compatibility/adversarial corpus: 942 STIX,
  640 whole-formula Classic, zero unrecovered results or parity mismatches.
  This deliberately includes malformed formulas and specialized constructs;
  it is not a statistical estimate of how often a user's notes fall back.
- Font selection is separate from document data. Any row/preview geometry
  must use the same requested font as the paint scene, and caches distinguish
  the requested identity even when the resolved face is Classic.

## Required before production

1. Extend AST coverage or expose the backend only to verified supported
   formulas; preserve deterministic whole-formula fallback and source offsets.
2. Use accurate glyph-ID atlas/hinting on low DPI where available (current
   STIX native path uses cached outlines), examine actual 1x/1.25x/1.5x raster
   behavior on Windows/Linux and 2x/3x Apple devices, light/dark. No real device
   was available for this prototype.
3. Verify line height, wrapping, scroll anchors, live editing, large outline
   and incremental layout latency on real platforms. The host settings
   integration invalidates layout/row/image caches and preserves the existing
   source. Confirm the invalidation and anchor behavior with interaction tests. Warm cache checks alone are not a
   scroll/render performance result.
4. Check actual package delta for each release target and distribution format;
   the measured standalone stripped proof binary is only a controlled proxy.
5. Add visual regressions for complex scripts, nested radicals, accents,
   large fences/operators, color, aligned math, long formulas, malformed
   input, CJK and emoji fallback, and platform parity. Preserve #78 rule
   raster behavior. Keep KaTeX as compatible default until visual review and
   performance/coverage gates pass.


## Refined prototype-size baseline (before host integration)

Rust 1.100.0; actual repository mathglyph source and exact RaTeX locked
checkout. A small headless manifest points at those sources, omits only the
native GPUI dev dependencies, and pins the selected dependency graph to
Flowie's Cargo.lock versions. Final results: 35/35 feature-on library tests
(including 12 new STIX checks), 23/23 feature-off tests, and 5/5 production
tolerant corpus/stress tests passed. The selected STIX tests include
conservative actual-curve collision and compound integral bounds; coverage
of every TeX command is **not** claimed.

A native GPUI example `cargo check --locked -p mathglyph --example stix_demo
--features gpui,experimental-stix` resolved the actual workspace lock and
downloaded/started compiling GPUI's native dependencies, but the 180-second
bounded attempt timed out before reaching the prototype example. It is not
a passed native build or device test.

Both release-size control and STIX binaries were compiled from the same
headless proof example, including its glyph outline/SVG rendering path,
using thin LTO, one codegen unit, opt-level 3, stripped externally.
| Standalone Linux x86_64 harness | Raw bytes | gzip -9 | XZ -9 |
| --- | ---: | ---: | ---: |
| KaTeX-only | 2,379,344 | 1,053,885 | 830,804 |
| KaTeX + refined STIX | 3,301,952 | 1,737,999 | 1,413,148 |
| Increment | **922,608** | **684,114** | **582,344** |

OTF itself: raw 838,652, gzip 643,879, XZ 551,012 bytes. The raw harness
difference beyond the OTF was about 83,956 bytes (code/linking; not a
separate library-size measurement). These measurements were captured after
the integral refinement, before an additional small finite-geometry guard;
actual installer, WASM and IPA size must be measured separately.

Five release-mode runs with 400 unique variants of eight supported formulas
per cold pass and 3,200 cache hits per warm pass yielded:
| P95 (median of five runs) | KaTeX | STIX |
| --- | ---: | ---: |
| Cold layout | 72.91 us | 107.44 us |
| Warm lookup | 0.210 us | 0.231 us |

No fixture fallback in the benchmark. Cold latency is approximately 47%
higher (+34.53 us absolute) and therefore does not yet meet the proposed
10% relative performance gate. Warm measurements have sub-microsecond
resolution and are noisy. Neither is proof of real UI rendering/scrolling
performance.


## Font preference contract

The named experimental fonts and fallback policy, not arbitrary font files,
are intentionally the scope of the chooser. Existing profiles with no
preference remain Classic. An unknown stored ID also maps to Classic.

`layout_with_font` returns a scene tagged with the **resolved** choice;
`layout_stix` exposes the fallback reason and `layout_stix_tolerant` preserves
legacy repair status and diagnostics. Host caches should key on **requested**
choice/revision plus source/style/size; FFI exposes the resolved choice and
revision for raster-image caches. Whole-formula fallback is therefore a normal,
deterministic compatibility behavior, not a new syntax error. Theme foreground,
text/cursor selection, math-source editing, and document storage are separate
from the face. Font names are stable IDs; UI can localize their labels.

Do not rename/subset the font without checking the OFL and MATH/GSUB references.
The full pinned OTF and OFL are included, and STIX license notices must be
present in distribution. No asset paths, glyph identifiers or face-specific
geometry should be serialized into notebooks.


## Windows-only local Cambria Math

Flowie can offer the **installed** Microsoft Cambria Math family on native
Windows only. The font is not bundled, downloaded, extracted into a file,
copied from Office, embedded in exports or passed over the UniFFI ABI.
[Microsoft's font redistribution FAQ](https://learn.microsoft.com/en-us/typography/fonts/font-faq)
distinguishes using installed Windows fonts from redistributing font assets.
[Microsoft lists Cambria Math](https://learn.microsoft.com/en-us/typography/font-list/cambria-math)
as a Microsoft-supplied font; availability depends on the user's installation.

The Windows-specific implementation asks the installed DirectWrite system
collection for Cambria Math, chooses an unsimulated regular face, requires
the built-in **local** font-file loader, retrieves the actual font file
reference and TTC face index, and reads a bounded fragment (32 MiB max)
only into private process memory. No guessed file name, arbitrary
filesystem enumeration, cloud/downloadable font collection or Office
private-path extraction. The internal family/full name, real OpenType MATH
constants/variants/glyph info, cmap, glyph bounds, and actual rendering of
the settings preview and a display integral must all validate before the
option appears. The loader is evaluated once per process: restart Flowie
after installing, updating or removing a system font.

The stable local preference ID is cambria_math; unavailable faces resolve
whole-formula to KaTeX Classic and the picker indicates the unavailable
preference. macOS, Linux, Web and iOS never access Windows font files or
expose Cambria as an available formula choice. Even if a future or imported
setting contains the ID, Classic renders safely. The public Apple/portable
FFI interface intentionally remains Classic/STIX only. Document source,
package/export bytes and synced content do not include local font data.

The same bounded OpenType backend handles both faces, with separate
layout/outline/metric/GSUB caches and actual GID namespaces. The local
version, TTC index and deterministic content fingerprint identify a
process-local rendering revision; stale/missing local GIDs are never
interpreted as Unicode. Cambria uses native MATH italic correction and
kerning with outline collision checks on integral side scripts, NOT the
STIX-specific optical tuck. Radicals use the actual local glyph's top ink
connector; unsupported geometry fails the entire formula back to Classic.
This is experimental, not a visual claim of Microsoft Word equivalence.

Verification does not include proprietary font fixtures:
- Windows-MSVC cross-check and Clippy compile the actual DirectWrite loader.
- OFL/mathglyph in-memory TTC tests verify selection of the correct index
  with a mixed text/math collection, reject a wrong name, malformed or
  no-MATH face, and distinguish face/cache fingerprints.
- A test-only modified copy of the existing open STIX data changes a MATH
  constant, proving different metrics/scale/face IDs, independent caches,
  and native versus STIX integral optics in the same engine.
- The Windows CI job runs a real local probe. If Cambria Math is absent or
  unsupported, it verifies whole-formula Classic fallback instead. No
  proprietary font data, paths, outline files or derived font identities
  are logged or uploaded. The optional direct Tiny Skia raster example
  produces only labeled PNG pixels at DPR 1/2 using actual shared scenes,
  no intermediate SVG/vector/font file. CI uploads those PNGs only when
  Cambria is available; otherwise the artifact step cleanly skips. Tiny
  Skia is a dev-only dependency already in the lock, not app overhead.
- Current Linux verification cannot claim actual Windows visual quality,
  installed Cambria face/version availability, native hinting or a real
  Windows device. We retain Classic default and ask for native visual QA.

Primary Windows APIs:
[GetSystemFontCollection](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefactory-getsystemfontcollection),
[GetFiles](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontface-getfiles),
[IDWriteLocalFontFileLoader](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nn-dwrite-idwritelocalfontfileloader),
[ReadFileFragment](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontfilestream-readfilefragment).
