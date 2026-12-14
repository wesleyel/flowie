//! Lossless **Markdown**, **indented plain-text**, and **OPML 2.0** outline parser and serializer,
//! using **[Flowie](https://flowie.org)** (<https://github.com/wesleyel/flowie>) as its
//! **reference specification**.
//!
//! `outlinemd` converts between flat text documents and hierarchical [`Item`] trees while
//! preserving Flowie's outliner semantics:
//!
//! - **Supported standards & protocols**:
//!   - **CommonMark / GFM-compatible outline Markdown** ([`parse_text`], [`to_markdown`]): 2-space
//!     nested lists (`-`, `*`, `+`, `•`, `1.`, `1)`), ATX headings (`#`–`######`, with `H4`–`H6`
//!     clamped to [`BlockKind::H3`]), GFM task checkboxes (`[ ]` / `[x]`) and struck-through
//!     completed bullets (`- ~~done~~`), multi-line blockquotes (`>`), fenced code blocks
//!     (```` ``` ```` / `~~~`), and standalone images (`![caption](path)`).
//!   - **Scoped left-aligned fenced display math (`$$…$$`)**: opening `$$` must align with the
//!     item's content column; pure `$$` fence lines permit internal blank lines and `- x` unary
//!     minus lines, whereas mid-line `$$` literals never cross into sibling or child items.
//!   - **Tab-indented plain text** ([`to_plain_text`], [`parse_text`]): `\t`-indented hierarchy
//!     with inline formatting markers stripped on non-code items while preserving code and LaTeX.
//!   - **OPML 2.0 + Workflowy HTML & XML namespaces** (`opml` feature: `parse_opml`, `to_opml`,
//!     `OpmlNamespace`): standard `<opml version="2.0">`, Workflowy `_note` / `_complete` and
//!     inline HTML conversion, plus pluggable XML extension namespaces for persistent IDs, live
//!     mirrors, fold state, and [`BlockKind`].
//! - **Key differences from conventional outliners & generic CommonMark parsers**:
//!   - **Body vs. Note separation**: trailing CommonMark hard breaks (`\`) continue `Item::text`,
//!     whereas unescaped indented non-marker lines populate `Item::note` (unlike Logseq `mldoc`
//!     merging all indented lines into the body, or CommonMark lazy paragraph continuations).
//!   - **Tree-preserving headings & code**: bare `#` headings nest following content on import and
//!     export inside the list as `- # Title`; childless `Code` items emit clean ```` ``` ````
//!     fences and fall back to list-item form when carrying notes, children, or completion.
//!   - **Flowie inline extensions**: [`strip_inline_markup`] understands `==highlight==` and
//!     Flowie `{color}…{/}` color spans alongside standard Markdown emphasis, code, and links.
//!
//! Disabling default features (`default-features = false`) yields a zero-dependency pure-Rust
//! Markdown and plain-text outline codec compatible with `wasm32-unknown-unknown`.
//!
//! # Quickstart
//!
//! ```
//! use outlinemd::{parse_text, to_markdown, BlockKind, Item};
//!
//! let md = "\
//! - # Architecture
//!   - [x] Zero-dependency Markdown codec
//!     Runs on native and wasm32
//!   - $$
//!     \\begin{aligned}
//!     a &= 1 \\\\
//!     b &= - x
//!     \\end{aligned}
//!     $$
//! ";
//!
//! let items: Vec<Item> = parse_text(md);
//! assert_eq!(items[0].kind, BlockKind::H1);
//! assert_eq!(items[0].children.len(), 2);
//! assert_eq!(items[0].children[0].note, "Runs on native and wasm32");
//! assert_eq!(parse_text::<String>(&to_markdown(&items)), items);
//! ```

pub mod markdown;
pub mod markup;
#[cfg(feature = "opml")]
pub mod opml;
pub mod utf16;

pub use markdown::{
    image_path, is_fenced_display_math_block, parse_document, parse_text, strip_inline_markup, to_markdown, to_plain_text,
    to_plain_text_with,
};
#[cfg(feature = "opml")]
pub use opml::{parse_opml, parse_opml_with_namespace, to_opml, to_opml_with_namespace, OpmlNamespace};

#[cfg(feature = "serde")]
fn none_id<Id>() -> Option<Id> {
    None
}

/// Visual block style of an outline node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BlockKind {
    /// Standard bulleted list item (`- text`).
    #[default]
    Bullet,
    /// Unbulleted prose paragraph.
    Paragraph,
    /// Level-1 heading (`# text` or `- # text`).
    H1,
    /// Level-2 heading (`## text` or `- ## text`).
    H2,
    /// Level-3 heading (`### text` or `- ### text`; deeper Markdown headings map here).
    H3,
    /// Checklist item (`- [ ] text` / `- [x] text`); uses [`Item::completed`] as its checked state.
    Todo,
    /// Blockquote (`- > text`).
    Quote,
    /// Fenced or monospace code block (```` ``` ```` / `~~~`), with no inline markup parsing.
    Code,
    /// Numbered list item (`1. text`).
    Numbered,
    /// Standalone image item (`- ![caption](path)`); [`Item::text`] holds the caption and
    /// [`Item::image`] holds the image name or path.
    Image,
}

impl BlockKind {
    /// Kinds that carry over when creating an adjacent sibling row in an outliner:
    /// checklists, numbered lists, and paragraphs.
    pub fn is_list(self) -> bool {
        matches!(self, BlockKind::Todo | BlockKind::Numbered | BlockKind::Paragraph)
    }

    /// The [`BlockKind`] a newly created sibling row next to `self` starts with.
    pub fn list_kind(self) -> BlockKind {
        if self.is_list() {
            self
        } else {
            BlockKind::Bullet
        }
    }

    /// All ten block kinds in stable discriminant order.
    pub const ALL: [BlockKind; 10] = [
        BlockKind::Bullet,
        BlockKind::Paragraph,
        BlockKind::H1,
        BlockKind::H2,
        BlockKind::H3,
        BlockKind::Todo,
        BlockKind::Quote,
        BlockKind::Code,
        BlockKind::Numbered,
        BlockKind::Image,
    ];

    /// Compact `0..10` integer encoding matching [`BlockKind::ALL`].
    pub fn to_u8(self) -> u8 {
        BlockKind::ALL.iter().position(|k| *k == self).unwrap_or(0) as u8
    }

    /// Decode an integer produced by [`BlockKind::to_u8`], falling back to [`BlockKind::Bullet`].
    pub fn from_u8(v: u8) -> BlockKind {
        BlockKind::ALL.get(v as usize).copied().unwrap_or_default()
    }

    /// Canonical lowercase identifier (`"bullet"`, `"paragraph"`, `"h1"`, …).
    pub fn name(self) -> &'static str {
        match self {
            BlockKind::Bullet => "bullet",
            BlockKind::Paragraph => "paragraph",
            BlockKind::H1 => "h1",
            BlockKind::H2 => "h2",
            BlockKind::H3 => "h3",
            BlockKind::Todo => "todo",
            BlockKind::Quote => "quote",
            BlockKind::Code => "code",
            BlockKind::Numbered => "numbered",
            BlockKind::Image => "image",
        }
    }

    /// Look up a [`BlockKind`] by its canonical [`BlockKind::name`].
    pub fn from_name(s: &str) -> Option<BlockKind> {
        BlockKind::ALL.iter().copied().find(|k| k.name() == s)
    }
}

/// Per-bullet metadata written as a trailing `[…]` tag block (Outline MD v1).
///
/// ```text
/// - 正文  [id:q5, star, collapsed, mirror:3f9a1c]
/// - [at:3f9a1c] 改后的正文
/// ```
///
/// Values stay strings: resolving a reference to a concrete [`Item::id`] is the application's
/// job (short ids, labels, and defaults like `home` all live there).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct Tags {
    /// `id:label` — name this new bullet so later bullets in the same document can refer to it.
    pub label: Option<String>,
    /// `at:ref` — this line addresses an existing bullet (anchor in insert mode, target in patch mode).
    pub at: Option<String>,
    /// `after:ref` — insert or move right after that bullet.
    pub after: Option<String>,
    /// `parent:ref` — move under that bullet.
    pub parent: Option<String>,
    /// `index:n` — position under `parent`.
    pub index: Option<usize>,
    /// `mirror:ref` — make this a live mirror of `ref`.
    pub mirror: Option<String>,
    /// `unmirror` — turn a mirror back into an ordinary bullet holding its shown content.
    pub unmirror: bool,
    /// `kind:name` — force the block kind (`h1`, `todo`, `quote`, `code`, …).
    pub kind: Option<BlockKind>,
    /// `image:path` — image caption bullet reading `path`.
    pub image: Option<String>,
    /// `star` — add to the starred list.
    pub star: bool,
    /// `unstar` — remove from the starred list.
    pub unstar: bool,
    /// `collapsed` (`Some(true)`) / `expanded` (`Some(false)`).
    pub collapsed: Option<bool>,
    /// `done` — mark completed.
    pub done: bool,
    /// `open` — reopen a completed bullet.
    pub open: bool,
    /// `delete` — delete this bullet (patch mode).
    pub delete: bool,
}

impl Tags {
    /// Whether no tag is set.
    pub fn is_empty(&self) -> bool {
        self == &Tags::default()
    }
}

/// Which grammar of Outline MD a document uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Mode {
    /// Plain outline: every line becomes a bullet (anchors only place their children).
    #[default]
    Insert,
    /// Edit list: every line addresses an existing bullet and changes only the fields it names.
    Patch,
}

/// A parsed Outline MD document: its [`Mode`] and its top-level items.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(bound = ""))]
pub struct Document<Id = String> {
    /// Insert or patch grammar.
    pub mode: Mode,
    /// Top-level items.
    pub items: Vec<Item<Id>>,
}

/// A detached outline node and its subtree, generic over an optional node identifier `Id`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(bound = ""))]
pub struct Item<Id = String> {
    /// Optional persistent node identifier (populated by namespace-aware OPML imports).
    #[cfg_attr(feature = "serde", serde(skip, default = "none_id"))]
    pub id: Option<Id>,
    /// Optional target node identifier when this item is a live mirror/transclusion.
    #[cfg_attr(feature = "serde", serde(skip, default = "none_id"))]
    pub mirror_of: Option<Id>,
    /// Primary text (or image caption when `kind == BlockKind::Image`).
    pub text: String,
    /// Secondary multi-line note attached under the item.
    #[cfg_attr(feature = "serde", serde(default))]
    pub note: String,
    /// Completion state (for `Todo` checkboxes or struck-through completed bullets).
    #[cfg_attr(feature = "serde", serde(default))]
    pub completed: bool,
    /// Block presentation kind.
    #[cfg_attr(feature = "serde", serde(default))]
    pub kind: BlockKind,
    /// Whether the item's children are folded in the outline view.
    #[cfg_attr(feature = "serde", serde(default))]
    pub collapsed: bool,
    /// Nested child items in display order.
    #[cfg_attr(feature = "serde", serde(default))]
    pub children: Vec<Item<Id>>,
    /// Stored image filename or relative/URL path when `kind == BlockKind::Image`.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "String::is_empty"))]
    pub image: String,
    /// Trailing `[…]` tag block metadata (Outline MD v1).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Tags::is_empty"))]
    pub tags: Tags,
}

impl<Id> Default for Item<Id> {
    fn default() -> Self {
        Self {
            id: None,
            mirror_of: None,
            text: String::new(),
            note: String::new(),
            completed: false,
            kind: BlockKind::Bullet,
            collapsed: false,
            children: Vec::new(),
            image: String::new(),
            tags: Tags::default(),
        }
    }
}

impl<Id> Item<Id> {
    /// Construct a plain [`BlockKind::Bullet`] item with the given `text`.
    pub fn new(text: &str) -> Self {
        Self { text: text.to_string(), ..Self::default() }
    }

    /// Total number of items across `items` and all descendants.
    pub fn count(items: &[Self]) -> usize {
        items.iter().map(|i| 1 + Self::count(&i.children)).sum()
    }
}

/// Auto-detect OPML XML (`<?xml` / `<opml`, when the `opml` feature is enabled) versus
/// Markdown / indented plain text.
pub fn parse_any<Id>(content: &str) -> Vec<Item<Id>> {
    #[cfg(feature = "opml")]
    {
        let head = content.trim_start();
        if head.starts_with("<?xml") || head.starts_with("<opml") {
            return opml::parse_opml_with_namespace(content, None);
        }
    }
    parse_text(content)
}

/// Like [`parse_any`], forwarding a custom [`OpmlNamespace`] when the input is OPML XML.
#[cfg(feature = "opml")]
pub fn parse_any_with_namespace<Id>(content: &str, ns: Option<&OpmlNamespace<'_, Id>>) -> Vec<Item<Id>> {
    let head = content.trim_start();
    if head.starts_with("<?xml") || head.starts_with("<opml") {
        opml::parse_opml_with_namespace(content, ns)
    } else {
        parse_text(content)
    }
}
