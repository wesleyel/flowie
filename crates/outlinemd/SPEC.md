# Outline MD v1

The wire format Flowie reads and writes for outlines: **CommonMark-compatible Markdown with a
trailing `[…]` tag block**, plus an optional **patch** mode for edits. Everything in this file is
normative for `outlinemd`; the conformance suite lives in [`spec_test/cases.txt`](spec_test/cases.txt)
and runs with `cargo test -p outlinemd --test spec`.

`outlinemd` only defines **syntax and the shape of the tree**. Resolving `at:3f9a1c` to an actual
bullet, creating mirrors, enforcing mirror rules, and applying patches belong to the application
(Flowie: `flowie-core::Tree::insert_outline`, `Tree::apply_edits`).

## 1. Documents

```text
document   := [ front-matter ] body
front-matter := "---" NL { key ":" value NL } "---" NL
```

Front matter is recognised only when it declares one of `outline-md` or `mode`. A `---` block
without those keys stays ordinary content.

| key | values | meaning |
| --- | --- | --- |
| `outline-md` | `1` | format version (optional, informational) |
| `mode` | `insert` (default), `patch` | how the body is applied |

`parse_document` returns `Document { mode, items }`; `parse_text` returns the items of an insert
document (front matter included, never stripped from unrelated documents).

**Insert mode** — every bullet becomes a node. A bullet carrying `at:` / `after:` / `parent:` is an
**anchor**: it creates nothing itself and only places its children.

**Patch mode** — every top-level bullet names an existing node and changes only the fields it sets.
Anchors do not nest; a patch document is a flat list.

## 2. Bullet bodies

A bullet body is the Markdown Flowie already understands:

| syntax | node |
| --- | --- |
| `- text` | bullet |
| `- [ ] text` / `- [x] text` | todo (`completed` when checked) |
| `- # text` / `- ## text` / `- ### text` | h1 / h2 / h3 (deeper Markdown headings clamp to h3) |
| `- > text` | quote |
| `1. text` | numbered |
| ```` ``` ```` … ```` ``` ```` | code (verbatim, one node per fence) |
| `- ![caption](path)` | image (caption in `text`, `path` in `image`) |
| indented non-list line | note line of the nearest open bullet |
| line ending in `\` | hard break; continues the body, not the note |
| `$$ … $$` at the body's left edge | display math block |

Inline markup is passed through verbatim (`**bold**`, `*italic*`, `~~strike~~`, `==highlight==`,
`{red}…{/}`, `` `code` ``, `[label](url)`, `$…$`).

## 3. Tag block

```text
tag-block := "[" entry { "," entry } "]"
entry     := key ":" value | flag
```

**Placement.** At the end of the bullet's first line, preceded by start-of-line or whitespace
(`- text  [star]`), or at the start of the line followed by whitespace or nothing
(`- [at:3f9a1c] text`, handy for patch lists). `to_markdown` always writes the trailing form.

**Recognition.** A bracketed group is a tag block only when *all* of these hold: it is at the very
end (or very start) of the line, it contains no `[` or `]`, every entry is in the vocabulary below,
and every value is within its charset. Otherwise the brackets stay **literal text** — so `[1]`,
`[note]`, `[id:见上]`, `[a, b]`, links, code spans and formulas never lose characters. A `[` inside
`[label](url)`, `` `…` `` or `$…$` is never a tag block.

**Charsets.** `id` label: `[A-Za-z0-9_-]{1,40}`. References (`at`, `after`, `parent`, `mirror`):
`[A-Za-z0-9_-]{1,64}` — the application decides whether that is a hex id prefix, a label or a
keyword like `home`. `index`: decimal. `image`: non-empty, no `[`, `]`, `,`.

| entry | mode | effect |
| --- | --- | --- |
| `id:label` | insert | name this new bullet; later bullets may reference `label`. Applications usually echo `$label = id:…` back |
| `id:ref` | patch | target of the edit (alias of `at:`, so `read --format outline` output can be patched as is) |
| `at:ref` | both | insert: the children go under that existing bullet. patch: the bullet being edited |
| `after:ref` | both | insert: the children go right after that bullet. patch: move the target there |
| `parent:ref`, `index:n` | both | place under another bullet at a position (patch: move) |
| `mirror:ref` | both | make the bullet a live mirror of `ref` (insert) or re-point it (patch) |
| `unmirror` | patch | turn a mirror back into an ordinary bullet keeping what it showed |
| `star` / `unstar` | both | starred list |
| `collapsed` / `expanded` | both | fold state |
| `done` / `open` | both | completion |
| `kind:name` | both | `bullet`, `paragraph`, `h1`, `h2`, `h3`, `todo`, `numbered`, `quote`, `code`, `image` |
| `image:path` | both | image caption bullet reading `path` (applications read it from their image folder) |
| `delete` | patch | delete the target |

**Precedence.** A tag block wins over the body's own syntax for `kind`, `collapsed` and `image`:
`- 图  [image:a.png]` is an image node whose caption is `图`, and `- 标题  [kind:h2]` is a level-2
heading whose text is `标题`. A `kind:` value outside the list makes the whole block literal.

**Escaping.** Write `\[` to keep a bracketed group that would otherwise be a tag block.

## 4. Notes

Notes are indented lines under a bullet. Both spellings are accepted; the first is what `.md`
exports, the second is what `read` prints:

```text
- 正文
  备注第一行
  备注第二行
```

```text
- 正文
  > 备注第一行
  > 备注第二行
```

A `> ` continuation line under a `quote` bullet continues the **quote body** instead, exactly as
Markdown does; the marker is only stripped for notes on other kinds.

## 5. Patch documents

```md
---
outline-md: 1
mode: patch
---

- [at:3f9a1c] 改后的正文
  > 新的备注
- [at:4aa07b, star, collapsed, kind:h2]
- [at:556677, mirror:3f9a1c]
- [at:668899, delete]
- [at:778899, after:3f9a1c]
- [at:99aabb]
  - find: 连续
  - replace: **连续**
  - all
```

- The body, if non-empty, replaces `text`; `> ` lines replace `note`; everything else in the tag
  block replaces only its own field. Unnamed fields never change.
- Child bullets of a patch bullet are **field edits**: `find:` and `replace:` (both required),
  optional `all` (replace every hit, otherwise the find must be unique) and `field: text|note`.
- Applying is all-or-nothing: every target resolves before anything changes, and the whole document
  is one undo step in applications that have undo.

## 6. Round trip

`to_markdown` writes the canonical form:

- one `- ` bullet per node, two spaces per level; notes as bare indented lines (never `> `);
- `h1`–`h3`, todo, quote, numbered and code use their Markdown markers; a `paragraph` is a bullet
  plus `[kind:paragraph]`, because a bare `- ` line would read back as a bullet;
- images as `![caption](path)`;
- the tag block last, in this order: `id`, `at`, `after`, `parent`, `index`, `mirror`, `kind`,
  `image`, `star`, `unstar`, `collapsed`/`expanded`, `unmirror`, `done`, `open`, `delete`;
- body text that would read back as a tag block is escaped: `[star]` becomes `\[star]`.

Therefore `parse_document(to_markdown(items))` reproduces `items` for every tree the parser built,
and `to_markdown(parse_document(to_markdown(items))) == to_markdown(items)` for any tree. Two known
losses, both because the tag block must sit at the end of the line:

1. A paragraph whose first line ends in an odd number of backslashes (it needs a two-space hard
   break) is written without its tags, so it reads back as a bullet.
2. Front matter is never emitted: the mode belongs to the document being sent, not to the tree.

## 7. Versioning

`outline-md: 1`. New entries may be added; unknown entries make the block literal, so an older reader
sees text rather than a half-applied change. Removing or re-meaning an entry requires version 2.
