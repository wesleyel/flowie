# outlinemd

Lossless **Markdown**, **indented plain-text**, and **OPML 2.0** outline parser and serializer, using **[Flowie](https://flowie.org)** (<https://github.com/wesleyel/flowie>) as its **reference specification**.

`outlinemd` is the canonical text and OPML document codec extracted from Flowie. While it has zero UI, database, or runtime dependencies (`default-features = false` is pure Rust with **zero external crates** and compiles on `wasm32-unknown-unknown`), its tree model ([`Item`], [`BlockKind`]) and disambiguation rules take **Flowie's outliner semantics as the authoritative standard**.

## Quickstart

```rust
use outlinemd::{parse_text, to_markdown, BlockKind, Item};

let md = "\
- # Project Plan
  - [x] Ship core parser\\
    Second line of body (Shift+Enter)
    Separate note attached to the item
  - $$
    \\begin{aligned}
    f(x) &= x^2 + 1 \\\\
    g(x) &= - x
    \\end{aligned}
    $$
";

let items: Vec<Item> = parse_text(md);
assert_eq!(items[0].kind, BlockKind::H1);
assert_eq!(items[0].children[0].text, "Ship core parser\nSecond line of body (Shift+Enter)");
assert_eq!(items[0].children[0].note, "Separate note attached to the item");

let round_tripped = to_markdown(&items);
assert_eq!(parse_text::<String>(&round_tripped), items);
```

## Supported Standards & Protocols

1. **CommonMark / GFM-Compatible Outline Markdown (`parse_text`, `to_markdown`)**:
   - **Indented list hierarchy**: 2-space nested unordered markers (`- `, `* `, `+ `, `• `) and ordered markers (`1. `, `1) `).
   - **Headings**: ATX headings (`#`–`######`) open nested outline sections during import (levels 1–3 map to `H1`–`H3`; levels 4–6 clamp to `H3`). On export, headings inside an outline serialize as `- # Title` / `- ## Title` / `- ### Title` so arbitrary parent-child nesting and sibling ordering are preserved.
   - **Tasks & completion**: GFM task checkboxes (`- [ ] `, `- [x] `, `- [X] `) for `BlockKind::Todo`, plus struck-through completed bullets (`- ~~done~~`) for completed non-todo items.
   - **Multi-line bodies vs. notes**: CommonMark hard line breaks (`\` at end of line, or `\` followed by two spaces `"  "`) continue `Item::text`, whereas indented non-marker lines without a hard break populate `Item::note`.
   - **Blockquotes**: `- > line 1` with indented `  > line 2` (and `  >` for blank quote lines) continue `Item::text` on `BlockKind::Quote`.
   - **Fenced code blocks**: ```` ``` ```` and `~~~` fences (dynamically lengthened when code contains backticks) map to `BlockKind::Code` with indentation preserved relative to the opening fence.
   - **Standalone images**: `- ![caption](path)` maps to `BlockKind::Image` (content-addressed `<64-hex>.<png|jpg|gif|webp|svg>` blob names automatically serialize under `images/<name>`).
2. **Scoped Left-Aligned Fenced Display Math (`$$…$$`)**:
   - Single-line inline (`$…$`) and display (`$$…$$`) math pass through verbatim.
   - Multi-line display math uses a **container-scoped left-aligned fence rule**: the opening `$$` must appear at the left edge of the item's content column (`item_indent + 2` inside a list item, or `0` in a top-level paragraph) and match a closing `$$` within the same item scope.
   - Pure `$$` fence lines (`$$\n…\n$$`) permit internal blank lines and leading `- ` (unary minus) lines; compact blocks (`$$\begin{aligned}\n…\n\end{aligned}$$`) merge only when free of blank lines and list markers. Mid-line `$$` literals (e.g. `Arli$$`, PHP/Perl `$$var`) never swallow sibling or child bullets, guaranteeing strict $O(N)$ linear-time parsing.
3. **Tab-Indented Plain Text (`to_plain_text`, `parse_text`)**:
   - Exports hierarchy with one `\t` per depth level, stripping inline formatting markers (`**bold**`, `*italic*`, `~~strike~~`, `==highlight==`, `` `code` ``, `[label](url)`, Flowie `{color}…{/}`, and `\` escapes) on non-code blocks while keeping code and LaTeX math verbatim.
   - On import, documents with no Markdown list markers or ATX headings treat every non-code line as an item structured purely by leading indentation.
4. **OPML 2.0, Workflowy HTML & XML Namespace Extensions (`opml` feature)**:
   - Standard `<opml version="2.0">` (`<head><title>`, `<body>`, nested `<outline text="…"/>`, `_note`, `_complete="true"`).
   - Automatic conversion of Workflowy inline HTML (`<b>`/`<strong>`, `<i>`/`<em>`, `<s>`/`<strike>`/`<del>`, `<code>`, `<mark>`, `<a href="…">`, `<br>`) into Markdown-lite syntax when importing foreign OPML files.
   - Pluggable XML namespace extensions via [`OpmlNamespace`] (used by Flowie's `xmlns:flowie="https://github.com/wesleyel/flowie/ns/opml/1"`) to losslessly round-trip persistent node IDs (`id`), live mirrors/transclusions (`mirrorOf`), notes (`note`), completion (`complete`), fold state (`collapsed`), and `BlockKind` (`kind`).

## Differences from Conventional Outliners & Generic Markdown Parsers

Because `outlinemd` follows **Flowie** as its reference specification, several design choices intentionally differ from generic CommonMark AST parsers and other outliners:

| Dimension | `outlinemd` (Flowie Standard) | Logseq (`mldoc`) | Obsidian / Generic CommonMark (`pulldown-cmark`, Pandoc) | Workflowy / Dynalist / Bike OPML |
| :--- | :--- | :--- | :--- | :--- |
| **Core Data Model** | Uniform recursive `Item<Id>` tree with 10 `BlockKind`s (`Bullet`, `Paragraph`, `H1`–`H3`, `Todo`, `Quote`, `Code`, `Numbered`, `Image`) | `- ` block tree with `key:: value` drawer properties | Document-centric heterogeneous AST (headings, paragraphs, lists, and code fences are distinct AST node types) | `<outline>` bullet tree (often restricted to bullets, headings, and todos) |
| **Multi-line Body vs. Item Note** | **Strictly separated in Markdown**: trailing `\` hard break continues `Item::text`; unescaped indented non-marker lines belong to `Item::note` | Indented lines merge into a single block body (no separate `note` field; metadata uses `key:: value`) | Indented lines without blank lines become lazy paragraph continuations (single space join) | Separate `_note` in OPML, but lost or conflated with body text in Markdown export |
| **Heading Hierarchy** | Bare `#`–`######` nest subsequent blocks by level on import (`H4`–`H6` clamp to `H3`); exported as `- # Title` list items so deep trees keep exact parent-child edges | `- # Title` blocks; bare `#` headings do not automatically parent subsequent `- ` siblings | `#` headings are flat sibling nodes in the AST and never own child blocks | Bike uses `type="heading"`; Workflowy encodes heading levels via attributes or HTML tags |
| **Multi-line `$$…$$` Math** | Left-aligned item-scoped fence: pure `$$` fences allow blank lines & `- x`; compact `$$\begin{…}…$$` splits on `- `; mid-line `$$` never crosses items ($O(N)$) | Indented `$$` inside `- ` block; sensitive to trailing spaces and indentation drift | `pulldown-cmark` & Pandoc forbid blank lines and split on `- `; `micromark` `mathFlow` requires standalone `$$` fences | Typically single-line LaTeX strings inside `text` attributes |
| **Code Blocks with Children / Notes** | Standalone childless `Code` items emit clean ```` ``` ```` fences; `Code` items that carry notes, children, or completion fall back to list-item form to preserve tree metadata | Fenced code lives inside a `- ` block body | Fenced code blocks are leaf blocks and cannot own child blocks or notes | Stored as plain text or custom OPML attributes |
| **Inline Styling & Colors** | Preserves Markdown-lite plus `==highlight==` and Flowie `{red\|orange\|yellow\|green\|blue\|purple\|gray}…{/}` color spans (stripped cleanly in `to_plain_text`) | Markdown / Org macros and HTML spans | CommonMark + GFM (`==highlight==` via plugins; no `{color}…{/}` span syntax) | Escaped inline HTML (`&lt;b&gt;`, `&lt;span class="colored…"&gt;`) inside XML attributes |
| **IDs & Live Mirrors** | Preserved via optional XML namespace attributes (`id`, `mirrorOf`) in OPML; resolved to content snapshots in Markdown | `id:: uuid` property lines and `((uuid))` block embeds in Markdown | `^block-id` suffixes and `![[file#^block-id]]` embeds | Internal IDs omitted or vendor-specific in OPML exports |

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `opml` | Yes | Enables OPML 2.0 parsing and serialization via `roxmltree`. |
| `serde` | Yes | Derives `Serialize` and `Deserialize` for `BlockKind` and `Item`. |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
