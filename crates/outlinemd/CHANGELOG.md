# Changelog

All notable changes to `outlinemd` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-08

### Added

- Initial extraction from Flowie (`flowie-core::io`) as a standalone, `wasm32`-compatible crate under `MIT OR Apache-2.0`.
- Generic `Item<Id>` tree representation and `BlockKind` (`Bullet`, `Paragraph`, `H1`–`H3`, `Todo`, `Quote`, `Code`, `Numbered`, `Image`).
- Lossless Markdown and indented plain-text outline parser and serializer (`parse_text`, `to_markdown`, `to_plain_text`, `to_plain_text_with`, `image_path`).
- Left-aligned fenced multi-line display math (`$$…$$`) scoping and `is_fenced_display_math_block` helper, preventing unclosed or mid-line `$$` literals from swallowing sibling or child list items.
- OPML 2.0 parser and serializer (`parse_opml`, `to_opml`, `OpmlNamespace`) with Workflowy HTML conversion and pluggable XML namespace extensions (`opml` feature).
