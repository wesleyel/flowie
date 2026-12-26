//! Controlled headless GPUI CJK scroll-regression benchmark scenarios (`flowie-debug bench-ui --scenario cjk-scroll`).
//!
//! Factorial matrix (`3 content × 2 sidebar`):
//! - Content:
//!   - `cjk_plain`: pure long Chinese prose (single `PilledText` per row; `!has_pills && !has_math`).
//!   - `cjk_single_tag`: identical visible non-whitespace character count with one trailing `#归档` tag
//!     (`has_pills == true`, entering `render_rich_pieces_with` + `tokens_preserving_pills`).
//!   - `cjk_single_math`: identical visible non-whitespace character count with one trailing `$a+b$`
//!     inline formula (`has_math == true`, entering `render_rich_pieces_with` + `tokens_preserving_pills`).
//! - Sidebar:
//!   - `sidebar_closed` (`sidebar_open = false`) vs `sidebar_open` (`sidebar_open = true`) at a fixed
//!     `1280x820` (`2x`) viewport where both states preserve the exact same `960px` reading column width,
//!     line wrapping, row height, and visible character count.

use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flowie_app::actions::keymap::KeymapEngine;
use flowie_app::commands::{builtin::register_builtins, install_commands, CommandRegistry};
use flowie_app::config::AppConfig;
use flowie_app::outline::node_page::HEAD;
use flowie_app::shell::app_shell::AppShell;
use flowie_app::Assets;
use flowie_core::markup::{self, Kind};
use flowie_core::{BlockKind, Item, NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use flowie_ui::platform;
use flowie_ui::text::rich::{self, Piece, Style};
use flowie_ui::ui::theme::Theme;
use gpui::{
    point, prelude::*, px, size, AnyWindowHandle, Font, HeadlessAppContext, Modifiers, MouseMoveEvent, PlatformInput, ScrollDelta,
    ScrollEvent, TouchPhase,
};
use serde::{Deserialize, Serialize};

use crate::headless::{headless_text_system, settle_window, BenchReport, HeadlessFrame, PagePerfStats};

pub const DEFAULT_SCROLLABLE_CJK_ROWS: usize = 360;
pub const DEFAULT_SIDEBAR_SECTIONS: usize = 48;
pub const DEFAULT_VISIBLE_CHARS_PER_ROW: usize = 150;
pub const DEFAULT_WARMUP_FRAMES: usize = 36;
pub const DEFAULT_SCROLL_FRAMES: usize = 150;
pub const BENCH_WINDOW_WIDTH: f32 = 1280.0;
pub const BENCH_WINDOW_HEIGHT: f32 = 820.0;
pub const BENCH_SCALE_FACTOR: f32 = 2.0;

const TAG_SUFFIX: &str = " #归档";
const TAG_TOKEN: &str = "#归档";
const TAG_VISIBLE_NON_WS_CHARS: usize = 3;

const MATH_SUFFIX: &str = " $a+b$";
const MATH_SOURCE: &str = "a+b";
const MATH_VISIBLE_NON_WS_CHARS: usize = 3;

/// 64 deterministic 4-character pure-CJK prose fragments (256 Han characters, zero ASCII/spaces/markup).
const CJK_CLAUSES: [&str; 64] = [
    "春江潮水",
    "连海平阔",
    "海上明月",
    "共潮生长",
    "滟滟随波",
    "千万里远",
    "何处春江",
    "无月明照",
    "江流宛转",
    "绕芳甸间",
    "月照花林",
    "皆似霰雪",
    "空里流霜",
    "不觉飞舞",
    "汀上白沙",
    "看不见影",
    "江天一色",
    "无纤尘染",
    "皎皎空中",
    "孤月轮转",
    "江畔何人",
    "初见月影",
    "江月何年",
    "初照人世",
    "人生代代",
    "无穷已矣",
    "江月年年",
    "望相似也",
    "不知江月",
    "待何人归",
    "但见长江",
    "送流水去",
    "白云一片",
    "去悠悠然",
    "青枫浦上",
    "不胜愁思",
    "谁家今夜",
    "扁舟子行",
    "何处相思",
    "明月楼台",
    "可怜楼上",
    "月裴回照",
    "应照离人",
    "妆镜台前",
    "玉户帘中",
    "卷不去影",
    "捣衣砧上",
    "拂还来风",
    "此时相望",
    "不相闻声",
    "愿逐月华",
    "流照君侧",
    "鸿雁长飞",
    "光不度远",
    "鱼龙潜跃",
    "水成文波",
    "昨夜闲潭",
    "梦落花影",
    "可怜春半",
    "不还家门",
    "江水流春",
    "去欲尽处",
    "江潭落月",
    "复西斜晖",
];

/// Content treatment for controlled CJK scroll scenarios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CjkContentKind {
    Plain,
    SingleTag,
    SingleMath,
}

impl CjkContentKind {
    pub const ALL: [CjkContentKind; 3] = [CjkContentKind::Plain, CjkContentKind::SingleTag, CjkContentKind::SingleMath];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Plain => "cjk_plain",
            Self::SingleTag => "cjk_single_tag",
            Self::SingleMath => "cjk_single_math",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plain" | "cjk-plain" | "cjk_plain" => Ok(Self::Plain),
            "tag" | "single-tag" | "single_tag" | "cjk-single-tag" | "cjk_single_tag" => Ok(Self::SingleTag),
            "math" | "formula" | "single-math" | "single_math" | "cjk-single-math" | "cjk_single_math" => Ok(Self::SingleMath),
            other => Err(format!("unknown --content `{other}` (expected all | plain | tag | math)")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContentFilter {
    #[default]
    All,
    Only(CjkContentKind),
}

impl ContentFilter {
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.trim().eq_ignore_ascii_case("all") {
            Ok(Self::All)
        } else {
            CjkContentKind::parse(raw).map(Self::Only)
        }
    }

    pub fn expand(self) -> Vec<CjkContentKind> {
        match self {
            Self::All => CjkContentKind::ALL.to_vec(),
            Self::Only(k) => vec![k],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarFilter {
    #[default]
    Both,
    Only(bool),
}

impl SidebarFilter {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "both" | "all" => Ok(Self::Both),
            "closed" | "off" | "false" | "0" => Ok(Self::Only(false)),
            "open" | "on" | "true" | "1" => Ok(Self::Only(true)),
            other => Err(format!("unknown --sidebar `{other}` (expected both | closed | open)")),
        }
    }

    pub fn expand(self) -> Vec<bool> {
        match self {
            Self::Both => vec![false, true],
            Self::Only(open) => vec![open],
        }
    }
}

/// Configuration for `flowie-debug bench-ui --scenario cjk-scroll`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CjkScrollOptions {
    pub scrollable_rows: usize,
    pub sidebar_sections: usize,
    pub visible_chars_per_row: usize,
    pub warmup_frames: usize,
    pub frames: usize,
    pub content: ContentFilter,
    pub sidebar: SidebarFilter,
    pub repeats: usize,
}

impl Default for CjkScrollOptions {
    fn default() -> Self {
        Self {
            scrollable_rows: DEFAULT_SCROLLABLE_CJK_ROWS,
            sidebar_sections: DEFAULT_SIDEBAR_SECTIONS,
            visible_chars_per_row: DEFAULT_VISIBLE_CHARS_PER_ROW,
            warmup_frames: DEFAULT_WARMUP_FRAMES,
            frames: DEFAULT_SCROLL_FRAMES,
            content: ContentFilter::All,
            sidebar: SidebarFilter::Both,
            repeats: 1,
        }
    }
}

impl CjkScrollOptions {
    pub fn validate(&self) -> Result<(), String> {
        if self.scrollable_rows < 24 {
            return Err(format!("scrollable_rows must be >= 24, got {}", self.scrollable_rows));
        }
        if self.sidebar_sections < 2 {
            return Err(format!("sidebar_sections must be >= 2, got {}", self.sidebar_sections));
        }
        if self.visible_chars_per_row < 16 {
            return Err(format!("--chars must be >= 16, got {}", self.visible_chars_per_row));
        }
        if self.frames == 0 {
            return Err("--frames must be >= 1".into());
        }
        if self.repeats == 0 {
            return Err("--repeats must be >= 1".into());
        }
        Ok(())
    }
}

/// Controlled scroll-regression telemetry attached to [`PagePerfStats`] for `cjk-scroll` scenes.
///
/// Note: `PagePerfStats::quad_count` counts painted `gpui::Quad` primitives (solid/rounded fills
/// and borders) in `Scene.quads`, NOT GPUI `Hitbox`es or Taffy element nodes. `rich_tokens_per_row`
/// reports the display-mode element fan-out per scrollable bullet (`1` single-block `PilledText`
/// for `cjk_plain` vs per-character `RichTextToken` / inline `Math` flex children when a pill or
/// inline formula is present).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrollSceneTelemetry {
    pub content_kind: String,
    pub sidebar_open: bool,
    pub repeat_index: usize,
    pub schedule_slot: usize,
    pub warmup_frames: usize,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub scale_factor: f32,
    pub list_viewport_width: f32,
    pub list_viewport_height: f32,
    pub content_column_width: f32,
    pub scrollable_cjk_rows: usize,
    pub visible_chars_per_row: usize,
    pub mounted_visible_rows: usize,
    pub mounted_visible_chars: usize,
    pub parsed_tag_count: usize,
    pub parsed_math_count: usize,
    pub rich_tokens_per_row: usize,
    pub first_row_height_px: f32,
    pub moved_frames: usize,
    pub start_scroll_px: f32,
    pub end_scroll_px: f32,
    pub peak_scroll_px: f32,
    pub cumulative_abs_scroll_px: f32,
    pub start_top_item: usize,
    pub end_top_item: usize,
    pub peak_top_item: usize,
    pub dispatch_p50_ms: f64,
    pub dispatch_p95_ms: f64,
    pub draw_p50_ms: f64,
    pub draw_p95_ms: f64,
    pub frame_samples_ms: Vec<f64>,
    pub draw_samples_ms: Vec<f64>,
    pub dispatch_samples_ms: Vec<f64>,
}

/// Static parse & display-tokenization summary for a single generated bullet string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayedRowInspection {
    pub visible_non_ws_chars: usize,
    pub tag_count: usize,
    pub math_count: usize,
    pub has_pills: bool,
    pub has_math: bool,
    pub rich_tokens_per_row: usize,
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Generates `char_count` deterministic pure-CJK characters (Han ideographs + `，` / `。`,
/// always ending on a Han ideograph, with zero whitespace or inline-markup trigger bytes).
pub fn generate_cjk_prose(row_ix: usize, char_count: usize) -> String {
    let mut out = String::with_capacity(char_count * 3);
    let mut state = (row_ix as u64).wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x4F1B_BCDC_BFA5_3E29;
    let mut emitted = 0usize;
    while emitted < char_count {
        state = splitmix64(state);
        let clause = CJK_CLAUSES[(state as usize) % CJK_CLAUSES.len()];
        for ch in clause.chars() {
            if emitted >= char_count {
                break;
            }
            let remaining_after = char_count - emitted - 1;
            if remaining_after > 0 && (emitted + 1).is_multiple_of(32) {
                out.push('。');
            } else if remaining_after > 0 && (emitted + 1).is_multiple_of(16) {
                out.push('，');
            } else {
                out.push(ch);
            }
            emitted += 1;
        }
    }
    debug_assert_eq!(out.chars().count(), char_count);
    out
}

/// Builds the raw text of scrollable row `row_ix` for `kind` with exact `visible_chars`
/// displayed non-whitespace characters.
pub fn build_cjk_row_text(kind: CjkContentKind, row_ix: usize, visible_chars: usize) -> String {
    match kind {
        CjkContentKind::Plain => generate_cjk_prose(row_ix, visible_chars),
        CjkContentKind::SingleTag => {
            let prefix = generate_cjk_prose(row_ix, visible_chars - TAG_VISIBLE_NON_WS_CHARS);
            format!("{prefix}{TAG_SUFFIX}")
        }
        CjkContentKind::SingleMath => {
            let prefix = generate_cjk_prose(row_ix, visible_chars - MATH_VISIBLE_NON_WS_CHARS);
            format!("{prefix}{MATH_SUFFIX}")
        }
    }
}

/// Inspects markup parsing (`Kind::Tag`, `Kind::Math`) and `flowie_ui::text::rich::build_display`
/// tokenization for `raw`, mirroring `NodePage::render_node_text_with_role`.
pub fn inspect_displayed_row(raw: &str, theme: &Theme) -> Result<DisplayedRowInspection, String> {
    let parsed = markup::parse_markup(raw);
    let mut tag_count = 0usize;
    let mut math_count = 0usize;
    for run in &parsed.runs {
        match &run.kind {
            Kind::Tag => {
                let slice = &raw[run.range.clone()];
                if slice != TAG_TOKEN {
                    return Err(format!("unexpected parsed tag `{slice}`, expected `{TAG_TOKEN}`"));
                }
                tag_count += 1;
            }
            Kind::Math { source, display } => {
                if *display {
                    return Err("expected inline `$...$` math, found display `$$...$$` math".into());
                }
                let src = &raw[source.clone()];
                if src != MATH_SOURCE {
                    return Err(format!("unexpected parsed math source `{src}`, expected `{MATH_SOURCE}`"));
                }
                let tol = rich::layout_math_tolerant(src, false).map_err(|e| format!("math layout failed: {e}"))?;
                if !tol.diagnostics.is_empty() {
                    return Err(format!("unexpected math repair diagnostics for `{src}`: {:?}", tol.diagnostics));
                }
                math_count += 1;
            }
            _ => {}
        }
    }

    let font: Font = gpui::font(theme.fonts.content);
    let style = Style { theme, font, color: theme.colors.text, completed: false, highlights: &[], code: false, overdue_before: None };
    let (pieces, _folded) = rich::build_display(raw, &style);
    let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
    let has_pills = pieces.iter().any(|p| matches!(p, Piece::Text { pills, .. } if !pills.is_empty()));

    let mut visible_non_ws_chars = 0usize;
    let mut tokenized_children = 0usize;
    for piece in &pieces {
        match piece {
            Piece::Text { text, pills, .. } => {
                visible_non_ws_chars += text.chars().filter(|c| !c.is_whitespace()).count();
                tokenized_children += rich::tokens_preserving_pills(text, pills).len();
            }
            Piece::Math { source, layout, diagnostics, .. } => {
                if layout.is_none() {
                    return Err(format!("Piece::Math `{source}` missing pre-resolved layout"));
                }
                if !diagnostics.is_empty() {
                    return Err(format!("Piece::Math `{source}` carried diagnostics: {diagnostics:?}"));
                }
                visible_non_ws_chars += source.chars().filter(|c| !c.is_whitespace()).count();
                tokenized_children += 1;
            }
        }
    }
    let rich_tokens_per_row = if !has_math && !has_pills { 1 } else { tokenized_children };

    Ok(DisplayedRowInspection { visible_non_ws_chars, tag_count, math_count, has_pills, has_math, rich_tokens_per_row })
}

pub struct SeededCjkOutline {
    pub tree: Tree,
    pub scrollable_ids: Vec<NodeId>,
    pub parsed_tag_count: usize,
    pub parsed_math_count: usize,
    pub rich_tokens_per_row: usize,
}

/// Seeds the controlled outline:
/// - `scrollable_rows` uniform depth-0 `Bullet` paragraphs at the top of Home (`ROOT`),
/// - followed by `sidebar_sections` constant pure-CJK directory parents (each with 1 child)
///   below the scroll range so `OutlineSidebar` renders an identical full rail across all
///   three content treatments without mixing directory headers into the scrolled viewport.
pub fn build_cjk_scroll_fixture(
    kind: CjkContentKind,
    scrollable_rows: usize,
    sidebar_sections: usize,
    visible_chars_per_row: usize,
    theme: &Theme,
) -> Result<SeededCjkOutline, String> {
    let mut items = Vec::with_capacity(scrollable_rows + sidebar_sections);
    let mut parsed_tag_count = 0usize;
    let mut parsed_math_count = 0usize;
    let mut expected_tokens_per_row = None;

    for r in 0..scrollable_rows {
        let text = build_cjk_row_text(kind, r, visible_chars_per_row);
        let info = inspect_displayed_row(&text, theme)?;
        if info.visible_non_ws_chars != visible_chars_per_row {
            return Err(format!(
                "row {r} ({}): visible_non_ws_chars={} != expected {visible_chars_per_row}",
                kind.slug(),
                info.visible_non_ws_chars
            ));
        }
        parsed_tag_count += info.tag_count;
        parsed_math_count += info.math_count;
        if let Some(prev) = expected_tokens_per_row {
            if prev != info.rich_tokens_per_row {
                return Err(format!("row {r} ({}): inconsistent rich_tokens_per_row {} vs {prev}", kind.slug(), info.rich_tokens_per_row));
            }
        } else {
            expected_tokens_per_row = Some(info.rich_tokens_per_row);
        }
        items.push(Item { text, kind: BlockKind::Bullet, ..Default::default() });
    }

    match kind {
        CjkContentKind::Plain if parsed_tag_count != 0 || parsed_math_count != 0 => {
            return Err(format!("cjk_plain unexpectedly parsed tags={parsed_tag_count}, math={parsed_math_count}"));
        }
        CjkContentKind::SingleTag if parsed_tag_count != scrollable_rows || parsed_math_count != 0 => {
            return Err(format!(
                "cjk_single_tag expected tags={scrollable_rows}, math=0; got tags={parsed_tag_count}, math={parsed_math_count}"
            ));
        }
        CjkContentKind::SingleMath if parsed_tag_count != 0 || parsed_math_count != scrollable_rows => {
            return Err(format!(
                "cjk_single_math expected tags=0, math={scrollable_rows}; got tags={parsed_tag_count}, math={parsed_math_count}"
            ));
        }
        _ => {}
    }

    for sec in 0..sidebar_sections {
        let label_tail = CJK_CLAUSES[sec % CJK_CLAUSES.len()];
        items.push(Item {
            text: format!("目录章节第{:02}部分：{label_tail}", sec + 1),
            kind: BlockKind::Bullet,
            children: vec![Item { text: format!("章节子项索引：{label_tail}"), kind: BlockKind::Bullet, ..Default::default() }],
            ..Default::default()
        });
    }

    let mut tree = Tree::new();
    let root_ids = tree.insert_items(ROOT, 0, &items);
    tree.expand_to_level(ROOT, usize::MAX);
    let scrollable_ids = root_ids[..scrollable_rows].to_vec();

    Ok(SeededCjkOutline {
        tree,
        scrollable_ids,
        parsed_tag_count,
        parsed_math_count,
        rich_tokens_per_row: expected_tokens_per_row.unwrap_or(1),
    })
}

/// Deterministic bidirectional trackpad-like scroll displacement sequence (`px` per frame;
/// positive scrolls downward, negative scrolls upward).
///
/// Uses an asymmetric `down_leg` / `up_leg` sawtooth so both downward row-mounting and upward
/// row-remounting are exercised while net displacement (`end_scroll_px - start_scroll_px`)
/// remains strictly positive for every `frames >= 1` and peak excursion stays inside the
/// uniform CJK row region.
pub fn scroll_displacement_sequence(frames: usize, scrollable_rows: usize) -> Vec<f32> {
    const STEPS: [f32; 6] = [20.0, 28.0, 36.0, 44.0, 36.0, 28.0];
    let down_leg = ((scrollable_rows.saturating_sub(16)) * 2 / 3).clamp(16, 100);
    let up_leg = (down_leg * 3 / 5).max(8);
    let cycle = down_leg + up_leg;
    (0..frames)
        .map(|f| {
            let mag = STEPS[f % STEPS.len()];
            if (f % cycle) < down_leg {
                mag
            } else {
                -mag
            }
        })
        .collect()
}

fn warmup_displacement_sequence(warmup_frames: usize) -> Vec<f32> {
    if warmup_frames == 0 {
        return Vec::new();
    }
    let half = (warmup_frames / 2).max(1);
    (0..warmup_frames).map(|f| if f < half { 32.0 } else { -32.0 }).collect()
}

fn quantiles(samples: &[f64]) -> (f64, f64, f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let p50 = sorted[n / 2];
    let p95 = sorted[((n * 95) / 100).min(n.saturating_sub(1))];
    let max = *sorted.last().unwrap_or(&0.0);
    let avg = sorted.iter().sum::<f64>() / (n as f64);
    (p50, p95, max, avg)
}

/// Counterbalanced interleaved schedule over `groups.len()` across `repeats` blocks:
/// - even blocks rotate forward by `(block / 2 * 2) % G`,
/// - odd blocks reverse the preceding even block (`ABBA` mirror), cancelling linear and monotonic drift.
pub fn interleaved_schedule<T: Copy>(groups: &[T], repeats: usize) -> Vec<(usize, usize, T)> {
    let g = groups.len();
    let mut out = Vec::with_capacity(g * repeats);
    if g == 0 {
        return out;
    }
    for block in 0..repeats {
        let shift = ((block / 2) * 2) % g;
        for pos in 0..g {
            let rotated = (pos + shift) % g;
            let idx = if block % 2 == 0 { rotated } else { (g - 1 - pos + shift) % g };
            out.push((block, out.len(), groups[idx]));
        }
    }
    out
}

fn scene_name(kind: CjkContentKind, sidebar_open: bool, repeats: usize, repeat_ix: usize) -> String {
    let sb = if sidebar_open { "sidebar_open" } else { "sidebar_closed" };
    if repeats <= 1 {
        format!("{}_{sb}", kind.slug())
    } else {
        format!("{}_{sb}_r{}", kind.slug(), repeat_ix + 1)
    }
}

fn run_single_cjk_scroll_scene(
    opts: &CjkScrollOptions,
    kind: CjkContentKind,
    sidebar_open: bool,
    repeat_index: usize,
    schedule_slot: usize,
) -> Result<(usize, usize, f64, PagePerfStats), String> {
    let host_platform = platform::create_host();
    let mut config = AppConfig::default();
    config.seen_version = Some(flowie_ui::build_info::running_version().to_string());
    config.sidebar_open = sidebar_open;

    let mut hcx = HeadlessAppContext::with_platform(headless_text_system(), Arc::new(Assets), || {
        if cfg!(target_os = "macos") {
            gpui_platform::current_headless_renderer()
        } else {
            Ok(gpui_platform::current_headless_renderer().ok().flatten())
        }
    });

    let cfg_for_init = config.clone();
    hcx.update(|cx| {
        platform::install_platform(host_platform.clone(), cx);
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        install_commands(reg, cx);
        mathglyph::load_fonts(cx);
        KeymapEngine::install(&cfg_for_init, host_platform.as_ref(), cx);
    });
    let default_theme = Theme::light();

    let t_seed = Instant::now();
    let seeded = build_cjk_scroll_fixture(kind, opts.scrollable_rows, opts.sidebar_sections, opts.visible_chars_per_row, &default_theme)?;
    let total_nodes = seeded.tree.len();
    let root_count = seeded.tree.children(ROOT).len();
    let seed_ms = t_seed.elapsed().as_secs_f64() * 1000.0;

    let settings_path =
        std::env::temp_dir().join(format!("flowie-bench-cjk-scroll-{}-{}-{}.json", std::process::id(), schedule_slot, kind.slug()));
    let (save_err_tx, save_err_rx) = futures::channel::mpsc::unbounded();
    let mut shell_slot = None;
    let win = hcx
        .open_window(size(px(BENCH_WINDOW_WIDTH), px(BENCH_WINDOW_HEIGHT)), |window, cx| {
            let shell = cx.new(|cx| {
                let mut s = AppShell::new(
                    Workspace::new(seeded.tree),
                    None,
                    Vec::new(),
                    settings_path.clone(),
                    config,
                    None,
                    Some(save_err_tx),
                    save_err_rx,
                    false,
                    cx,
                );
                s.attach_window(window, cx);
                s
            });
            shell_slot = Some(shell.clone());
            cx.new(|_| HeadlessFrame { shell, chrome: false })
        })
        .map_err(|e| format!("failed to open headless scroll bench window: {e}"))?;

    let shell = shell_slot.expect("shell initialized");
    let any_win: AnyWindowHandle = win.into();
    hcx.simulate_window_scale_factor_change(any_win, BENCH_SCALE_FACTOR);
    let (initial_draw_ms, _) = settle_window(&mut hcx, any_win, &shell);

    // Ensure any background `refine_when_idle` height-estimation pass is completely drained before warmup.
    hcx.allow_parking();
    for _ in 0..8 {
        hcx.advance_clock(Duration::from_millis(20));
        hcx.run_until_parked();
    }
    let _ = hcx.update_window(any_win, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    hcx.forbid_parking();

    // Park mouse cursor dead-center in the window (`x=640, y=410`), which sits inside the 960px
    // reading column whether the 240px left sidebar is closed (`[160..1120]`) or open (`[280..1240]`).
    let scroll_pos = point(px(BENCH_WINDOW_WIDTH * 0.5), px(BENCH_WINDOW_HEIGHT * 0.5));
    hcx.update_window(any_win, |_, window, cx| {
        let _ = window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent { position: scroll_pos, pressed_button: None, modifiers: Modifiers::default() }),
            cx,
        );
        window.draw(cx).clear(cx);
    })
    .map_err(|e| format!("headless pointer init failed: {e}"))?;

    // Inspect initial settled viewport & visible character metrics at top-of-page (`scroll_px = 0`).
    let (
        viewport_width,
        viewport_height,
        actual_scale,
        list_viewport_width,
        list_viewport_height,
        content_column_width,
        first_row_height_px,
        mounted_visible_rows,
    ) = hcx
        .update_window(any_win, |_, window, cx| {
            let vp = window.viewport_size();
            let scale = window.scale_factor();
            let np = shell.read(cx).page_host.read(cx).node_page.read(cx);
            let list_vp = np.list.viewport_bounds();
            let first_bounds = np.row_bounds(seeded.scrollable_ids[0], cx);
            let col_w = first_bounds.map_or(0.0, |b| f32::from(b.size.width));
            let row_h = first_bounds.map_or(0.0, |b| f32::from(b.size.height));
            let on_screen = seeded.scrollable_ids.iter().filter(|&&id| np.row_on_screen(id)).count();
            (
                f32::from(vp.width),
                f32::from(vp.height),
                scale,
                f32::from(list_vp.size.width),
                f32::from(list_vp.size.height),
                col_w,
                row_h,
                on_screen,
            )
        })
        .map_err(|e| format!("headless geometry query failed: {e}"))?;

    // Warmup scroll pass: warms CoreText glyph shaping, Metal sprite atlas, and layout arenas,
    // then resets cleanly back to `scroll_px = 0` before timed frames begin.
    for dy in warmup_displacement_sequence(opts.warmup_frames) {
        hcx.update_window(any_win, |_, window, cx| {
            let ev = PlatformInput::Scroll(ScrollEvent {
                position: scroll_pos,
                delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            });
            let _ = window.dispatch_event(ev, cx);
            window.draw(cx).clear(cx);
        })
        .map_err(|e| format!("headless warmup scroll failed: {e}"))?;
    }
    hcx.update(|cx| {
        shell.update(cx, |s, cx| {
            s.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| np.scroll_to_px(0.0, None, cx));
            });
        });
    });
    for _ in 0..2 {
        hcx.update_window(any_win, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .map_err(|e| format!("headless post-warmup reset draw failed: {e}"))?;
    }

    let read_scroll_pos = |hcx: &mut HeadlessAppContext| -> (f32, usize) {
        hcx.update(|cx| {
            let np = shell.read(cx).page_host.read(cx).node_page.read(cx);
            let top_px = np.heights.scroll_model(&np.list, Rc::new(Cell::new(false))).top() as f32;
            let top_item = np.list.logical_scroll_top().item_ix;
            (top_px, top_item)
        })
    };

    let (start_scroll_px, start_top_item) = read_scroll_pos(&mut hcx);
    let mut prev_scroll_px = start_scroll_px;
    let mut peak_scroll_px = start_scroll_px;
    let mut peak_top_item = start_top_item;
    let mut cumulative_abs_scroll_px = 0.0_f32;
    let mut moved_frames = 0usize;
    let mut quad_count = 0usize;

    let steps = scroll_displacement_sequence(opts.frames, opts.scrollable_rows);
    let mut dispatch_samples_ms = Vec::with_capacity(steps.len());
    let mut draw_samples_ms = Vec::with_capacity(steps.len());
    let mut frame_samples_ms = Vec::with_capacity(steps.len());

    for dy in steps {
        let (disp_ms, draw_ms, quads) = hcx
            .update_window(any_win, |_, window, cx| {
                let ev = PlatformInput::Scroll(ScrollEvent {
                    position: scroll_pos,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                });
                let t_disp = Instant::now();
                let _ = window.dispatch_event(ev, cx);
                let disp_ms = t_disp.elapsed().as_secs_f64() * 1000.0;

                let t_draw = Instant::now();
                window.draw(cx).clear(cx);
                let draw_ms = t_draw.elapsed().as_secs_f64() * 1000.0;

                (disp_ms, draw_ms, window.painted_quads().len())
            })
            .map_err(|e| format!("headless timed scroll frame failed: {e}"))?;

        dispatch_samples_ms.push(disp_ms);
        draw_samples_ms.push(draw_ms);
        frame_samples_ms.push(disp_ms + draw_ms);
        quad_count = quads;

        let (cur_px, cur_item) = read_scroll_pos(&mut hcx);
        let step_moved = (cur_px - prev_scroll_px).abs();
        if step_moved > 0.5 {
            moved_frames += 1;
            cumulative_abs_scroll_px += step_moved;
        }
        if cur_px > peak_scroll_px {
            peak_scroll_px = cur_px;
        }
        if cur_item > peak_top_item {
            peak_top_item = cur_item;
        }
        prev_scroll_px = cur_px;
    }

    let (end_scroll_px, end_top_item) = read_scroll_pos(&mut hcx);
    let _ = fs::remove_file(&settings_path);

    if moved_frames == 0 || peak_scroll_px <= start_scroll_px + 1.0 || peak_top_item <= HEAD {
        return Err(format!(
            "scroll scenario `{}` (sidebar_open={sidebar_open}) did not advance viewport: start_px={start_scroll_px}, peak_px={peak_scroll_px}, end_px={end_scroll_px}, moved_frames={moved_frames}/{}",
            kind.slug(),
            opts.frames
        ));
    }

    let (p50_ms, p95_ms, max_ms, avg_ms) = quantiles(&frame_samples_ms);
    let (dispatch_p50_ms, dispatch_p95_ms, _, _) = quantiles(&dispatch_samples_ms);
    let (draw_p50_ms, draw_p95_ms, _, _) = quantiles(&draw_samples_ms);

    let stats = PagePerfStats {
        scene: scene_name(kind, sidebar_open, opts.repeats, repeat_index),
        frames: opts.frames,
        initial_draw_ms,
        p50_ms,
        p95_ms,
        max_ms,
        avg_ms,
        quad_count,
        scroll: Some(ScrollSceneTelemetry {
            content_kind: kind.slug().to_string(),
            sidebar_open,
            repeat_index,
            schedule_slot,
            warmup_frames: opts.warmup_frames,
            viewport_width,
            viewport_height,
            scale_factor: actual_scale,
            list_viewport_width,
            list_viewport_height,
            content_column_width,
            scrollable_cjk_rows: opts.scrollable_rows,
            visible_chars_per_row: opts.visible_chars_per_row,
            mounted_visible_rows,
            mounted_visible_chars: mounted_visible_rows * opts.visible_chars_per_row,
            parsed_tag_count: seeded.parsed_tag_count,
            parsed_math_count: seeded.parsed_math_count,
            rich_tokens_per_row: seeded.rich_tokens_per_row,
            first_row_height_px,
            moved_frames,
            start_scroll_px,
            end_scroll_px,
            peak_scroll_px,
            cumulative_abs_scroll_px,
            start_top_item,
            end_top_item,
            peak_top_item,
            dispatch_p50_ms,
            dispatch_p95_ms,
            draw_p50_ms,
            draw_p95_ms,
            frame_samples_ms,
            draw_samples_ms,
            dispatch_samples_ms,
        }),
    };

    Ok((total_nodes, root_count, seed_ms, stats))
}

/// Runs the controlled `3 content × 2 sidebar` CJK scroll benchmark scenarios.
pub fn run_cjk_scroll_benchmark(opts: &CjkScrollOptions) -> Result<BenchReport, String> {
    opts.validate()?;
    let contents = opts.content.expand();
    let sidebars = opts.sidebar.expand();
    let mut groups = Vec::with_capacity(contents.len() * sidebars.len());
    for &c in &contents {
        for &sb in &sidebars {
            groups.push((c, sb));
        }
    }
    let schedule = interleaved_schedule(&groups, opts.repeats);
    let mut scenes = Vec::with_capacity(schedule.len());
    let mut node_count = 0usize;
    let mut root_count = 0usize;
    let mut total_seed_ms = 0.0_f64;

    for (repeat_ix, slot_ix, (kind, sidebar_open)) in schedule {
        let (nodes, roots, seed_ms, stats) = run_single_cjk_scroll_scene(opts, kind, sidebar_open, repeat_ix, slot_ix)?;
        node_count = nodes;
        root_count = roots;
        total_seed_ms += seed_ms;
        scenes.push(stats);
    }
    let avg_seed_ms = if scenes.is_empty() { 0.0 } else { total_seed_ms / (scenes.len() as f64) };

    Ok(BenchReport { node_count, root_count, seed_ms: avg_seed_ms, scenes })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    // 150 visible characters: 147 prose glyphs, nine punctuation marks
    // attached to their preceding Han glyph, one space and one tag or formula.
    const RICH_CHILDREN: usize = 147 - 9 + 1 + 1;

    #[test]
    fn cjk_scroll_fixture_keeps_equal_visible_chars_and_parses_tag_and_math() {
        let theme = Theme::light();
        let rows = 32usize;
        let chars_per_row = 150usize;

        let plain = build_cjk_scroll_fixture(CjkContentKind::Plain, rows, 6, chars_per_row, &theme).unwrap();
        let tagged = build_cjk_scroll_fixture(CjkContentKind::SingleTag, rows, 6, chars_per_row, &theme).unwrap();
        let math = build_cjk_scroll_fixture(CjkContentKind::SingleMath, rows, 6, chars_per_row, &theme).unwrap();

        assert_eq!(plain.tree.len(), tagged.tree.len());
        assert_eq!(plain.tree.len(), math.tree.len());

        assert_eq!((plain.parsed_tag_count, plain.parsed_math_count), (0, 0));
        assert_eq!((tagged.parsed_tag_count, tagged.parsed_math_count), (rows, 0));
        assert_eq!((math.parsed_tag_count, math.parsed_math_count), (0, rows));

        assert_eq!(plain.rich_tokens_per_row, 1);
        assert_eq!(tagged.rich_tokens_per_row, RICH_CHILDREN);
        assert_eq!(math.rich_tokens_per_row, RICH_CHILDREN);

        for r in 0..rows {
            let p_raw = build_cjk_row_text(CjkContentKind::Plain, r, chars_per_row);
            let t_raw = build_cjk_row_text(CjkContentKind::SingleTag, r, chars_per_row);
            let m_raw = build_cjk_row_text(CjkContentKind::SingleMath, r, chars_per_row);

            let p_info = inspect_displayed_row(&p_raw, &theme).unwrap();
            let t_info = inspect_displayed_row(&t_raw, &theme).unwrap();
            let m_info = inspect_displayed_row(&m_raw, &theme).unwrap();

            assert_eq!(t_raw.matches(['，', '。']).count(), 9);
            assert_eq!(m_raw.matches(['，', '。']).count(), 9);
            assert_eq!(p_info.visible_non_ws_chars, chars_per_row);
            assert_eq!(t_info.visible_non_ws_chars, chars_per_row);
            assert_eq!(m_info.visible_non_ws_chars, chars_per_row);

            assert!(!p_info.has_pills && !p_info.has_math);
            assert!(t_info.has_pills && !t_info.has_math && t_info.tag_count == 1);
            assert!(!m_info.has_pills && m_info.has_math && m_info.math_count == 1);
        }
    }

    #[test]
    fn cjk_scroll_displacement_sequence_is_deterministic_and_bidirectional() {
        let seq_a = scroll_displacement_sequence(150, DEFAULT_SCROLLABLE_CJK_ROWS);
        let seq_b = scroll_displacement_sequence(150, DEFAULT_SCROLLABLE_CJK_ROWS);
        assert_eq!(seq_a, seq_b);
        assert_eq!(seq_a.len(), 150);
        assert!(seq_a.iter().any(|&dy| dy > 0.0), "expected downward steps");
        assert!(seq_a.iter().any(|&dy| dy < 0.0), "expected upward steps");

        let net: f32 = seq_a.iter().sum();
        assert!(net > 500.0, "expected strictly positive net displacement, got {net}");

        let groups = [0, 1, 2, 3, 4, 5];
        let sched = interleaved_schedule(&groups, 4);
        assert_eq!(sched.len(), 24);
        for g in groups {
            assert_eq!(sched.iter().filter(|&&(_, _, item)| item == g).count(), 4);
        }
        // Adjacent blocks reverse/rotate order so no group is pinned to fixed early or late slots.
        let b0: Vec<i32> = sched[0..6].iter().map(|x| x.2).collect();
        let b1: Vec<i32> = sched[6..12].iter().map(|x| x.2).collect();
        let b2: Vec<i32> = sched[12..18].iter().map(|x| x.2).collect();
        assert_ne!(b0, b1);
        assert_ne!(b0, b2);
        assert_ne!(b1, b2);
    }

    #[test]
    fn cjk_scroll_benchmark_moves_viewport_equally_across_all_six_groups() {
        let opts = CjkScrollOptions {
            scrollable_rows: 48,
            sidebar_sections: 8,
            visible_chars_per_row: 150,
            warmup_frames: 4,
            frames: 14,
            content: ContentFilter::All,
            sidebar: SidebarFilter::Both,
            repeats: 1,
        };
        let report = run_cjk_scroll_benchmark(&opts).unwrap();
        assert_eq!(report.scenes.len(), 6);

        let first = report.scenes[0].scroll.as_ref().expect("scroll telemetry");
        assert_eq!(first.viewport_width, BENCH_WINDOW_WIDTH);
        assert_eq!(first.viewport_height, BENCH_WINDOW_HEIGHT);
        assert_eq!(first.scale_factor, BENCH_SCALE_FACTOR);
        assert!((first.content_column_width - 960.0).abs() < 0.5, "expected 960px reading column, got {}", first.content_column_width);
        assert!(first.mounted_visible_rows >= 6, "expected multiple mounted rows, got {}", first.mounted_visible_rows);

        for scene in &report.scenes {
            assert_eq!(scene.frames, 14);
            let sc = scene.scroll.as_ref().expect("scroll telemetry");
            assert_eq!(sc.frame_samples_ms.len(), 14);
            assert_eq!(sc.draw_samples_ms.len(), 14);
            assert_eq!(sc.dispatch_samples_ms.len(), 14);

            // Fixed viewport, identical 960px reading column width, identical row height & visible char count
            // across all 3 content treatments AND across sidebar closed vs sidebar open.
            assert_eq!(sc.viewport_width, first.viewport_width, "{}", scene.scene);
            assert_eq!(sc.viewport_height, first.viewport_height, "{}", scene.scene);
            assert!((sc.list_viewport_height - first.list_viewport_height).abs() < 0.5, "{}", scene.scene);
            assert!((sc.content_column_width - first.content_column_width).abs() < 0.5, "{}", scene.scene);
            assert!((sc.first_row_height_px - first.first_row_height_px).abs() < 0.5, "{}", scene.scene);
            assert_eq!(sc.mounted_visible_rows, first.mounted_visible_rows, "{}", scene.scene);
            assert_eq!(sc.mounted_visible_chars, first.mounted_visible_chars, "{}", scene.scene);

            // Effective scroll movement & identical displacement trajectory across all 6 groups.
            assert_eq!(sc.moved_frames, 14, "every scroll frame must move the viewport in {}", scene.scene);
            assert!(sc.start_scroll_px < 1.0, "{}", scene.scene);
            assert!(sc.peak_scroll_px > 200.0, "{}", scene.scene);
            assert!(sc.end_scroll_px > 200.0, "{}", scene.scene);
            assert!(sc.peak_top_item > sc.start_top_item, "{}", scene.scene);
            assert!((sc.end_scroll_px - first.end_scroll_px).abs() < 1.0, "{}", scene.scene);
            assert!((sc.peak_scroll_px - first.peak_scroll_px).abs() < 1.0, "{}", scene.scene);
            assert_eq!(sc.end_top_item, first.end_top_item, "{}", scene.scene);

            // Tag / formula parse verification and non-conflation of `quad_count` vs rich token elements.
            match sc.content_kind.as_str() {
                "cjk_plain" => {
                    assert_eq!((sc.parsed_tag_count, sc.parsed_math_count, sc.rich_tokens_per_row), (0, 0, 1));
                }
                "cjk_single_tag" => {
                    assert_eq!((sc.parsed_tag_count, sc.parsed_math_count, sc.rich_tokens_per_row), (48, 0, RICH_CHILDREN));
                    // `quad_count` only reflects painted background/border quads (e.g. +1 pill quad per
                    // visible tagged row), not the per-row count of wrapping units.
                    assert!(
                        scene.quad_count < sc.mounted_visible_rows * sc.rich_tokens_per_row,
                        "painted_quads ({}) must not be confused with wrapping units ({})",
                        scene.quad_count,
                        sc.mounted_visible_rows * sc.rich_tokens_per_row
                    );
                }
                "cjk_single_math" => {
                    assert_eq!((sc.parsed_tag_count, sc.parsed_math_count, sc.rich_tokens_per_row), (0, 48, RICH_CHILDREN));
                }
                other => panic!("unexpected content_kind `{other}`"),
            }
        }
    }

    #[test]
    fn bench_ui_cli_parser_preserves_default_behavior_and_validates_cjk_scroll_flags() {
        use crate::headless::{parse_bench_ui_args, BenchUiCommand};

        let argv = |xs: &[&str]| -> Vec<String> { xs.iter().map(|s| s.to_string()).collect() };

        assert_eq!(parse_bench_ui_args(&argv(&[])).unwrap(), BenchUiCommand::Default { nodes: 5000, frames: 20, out_path: None });
        assert_eq!(
            parse_bench_ui_args(&argv(&["--nodes", "1200", "--frames", "10", "--out", "/tmp/a.json"])).unwrap(),
            BenchUiCommand::Default { nodes: 1200, frames: 10, out_path: Some(PathBuf::from("/tmp/a.json")) }
        );
        assert_eq!(parse_bench_ui_args(&argv(&["--help"])).unwrap(), BenchUiCommand::Help);

        // Scenario-specific flags are rejected without `--scenario cjk-scroll`.
        assert!(parse_bench_ui_args(&argv(&["--content", "tag"])).is_err());

        // `--scenario cjk-scroll` defaults to >=120 frames (150) and parses targeted group flags.
        let parsed = parse_bench_ui_args(&argv(&[
            "--scenario",
            "cjk-scroll",
            "--content",
            "tag",
            "--sidebar",
            "open",
            "--warmup",
            "40",
            "--frames",
            "150",
            "--chars",
            "160",
            "--repeats",
            "3",
        ]))
        .unwrap();
        match parsed {
            BenchUiCommand::CjkScroll { opts, out_path } => {
                assert_eq!(out_path, None);
                assert_eq!(opts.content, ContentFilter::Only(CjkContentKind::SingleTag));
                assert_eq!(opts.sidebar, SidebarFilter::Only(true));
                assert_eq!(opts.warmup_frames, 40);
                assert_eq!(opts.frames, 150);
                assert_eq!(opts.visible_chars_per_row, 160);
                assert_eq!(opts.repeats, 3);
            }
            other => panic!("expected CjkScroll, got {other:?}"),
        }
        assert!(parse_bench_ui_args(&argv(&["--scenario", "unknown"])).is_err());
        assert!(parse_bench_ui_args(&argv(&["--scenario", "cjk-scroll", "--chars", "4"])).is_err());
    }
}
