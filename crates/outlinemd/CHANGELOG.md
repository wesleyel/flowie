# Changelog

All notable changes to `outlinemd` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `markup::can_start_tag`: whether a `#tag` or `@mention` can start after a character.
- `markup::Span::is_revealed_by`: whether an editor with its caret at a place shows a span as typed.
- `outlinemd::markup`: domain-free inline markup parser (`parse`, `parse_markup`, `Markup`, `Run`, `Kind`, `Span`, `SpanKind`, `COLORS`, `is_tag_char`, `internal_link_id`, `date_len`, `plain_text`, `plain_text_cow`, `plain_text_range`) and case-insensitive substring highlight matcher (`find_highlights`), extracted from `flowie-core`.

### Changed

- `markup`: bare URLs end at Chinese punctuation; URLs and dates are recognized right after Chinese, Japanese and Korean characters, and tags after Chinese punctuation.
- `markup`: `==` opens a highlight only when text follows it directly, so `a == b` stays text.
- `markup`: `__bold__` is bold.
- `markup`: URLs may contain balanced parentheses, both bare and in `[label](url)`.
- `markup`: `[label](url "title")` is a link; `markup::link_target` reads the address and title.
- `markup`: styles inside the label of a web link apply to it, so such a label can be several `Kind::Link` runs.
- `\` escapes any ASCII punctuation, as in CommonMark.
- `strip_inline_markup` uses the `markup` parser, so exported text matches what is shown.

## [0.1.0] - 2026-12-08

### Added

- Initial extraction from Flowie (`flowie-core::io`) as a standalone, `wasm32`-compatible crate under `MIT OR Apache-2.0`.
- Generic `Item<Id>` tree representation and `BlockKind` (`Bullet`, `Paragraph`, `H1`–`H3`, `Todo`, `Quote`, `Code`, `Numbered`, `Image`).
- Lossless Markdown and indented plain-text outline parser and serializer (`parse_text`, `to_markdown`, `to_plain_text`, `to_plain_text_with`, `image_path`).
- Left-aligned fenced multi-line display math (`$$…$$`) scoping and `is_fenced_display_math_block` helper, preventing unclosed or mid-line `$$` literals from swallowing sibling or child list items.
- OPML 2.0 parser and serializer (`parse_opml`, `to_opml`, `OpmlNamespace`) with Workflowy HTML conversion and pluggable XML namespace extensions (`opml` feature).
