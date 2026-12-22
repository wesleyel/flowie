# Performance & Benchmarks

## 一份大纲，七个动作 / One outline, seven actions

**在一份有 247,001 个条目的大纲里输入一个字，多久能画好下一帧？** 把整页收成一行、再全部展开，哪一步更慢？同一份中英混排大纲还可以单独测查找和文件读写。每个动作都列出首次、P50 和 P95，先看总耗时，再看时间花在哪里。

**How long does it take to draw the next frame after typing one character into a 247,001-row outline?** Compare that with folding the whole page to one row and opening it again. Run page find and Markdown transfers on the same bilingual outline. Each action in the report starts with the time for the whole action, then breaks it down by stage.

| 场景 / Workload | 动作 / Action | 分阶段计时 / Timed stages |
|:--|:--|:--|
| 编辑 / Edit | 在可见行输入「字」 / Insert one CJK character | 更新正文 → 绘制首帧 / Apply edit → draw |
| | 全部收起 / Fold all | 更新展开状态和行 → 绘制 1 行 / Update outline → draw one row |
| | 全部展开 / Unfold all | 恢复各级和行 → 绘制首屏 / Restore rows → draw viewport |
| 页内查找 / Page find | 新查 `journey` / New search | 提交查询 → 分片扫描与应用 → 结果帧 / Dispatch → settle → draw |
| | 追加 `n` 收窄 / Refine to `journeyn` | 提交查询 → 筛选并应用 → 结果帧 / Dispatch → settle → draw |
| 文件 / Markdown | 导入到空库 / Import into a fresh DB | 读文件 → 解析 → 映射并建树 → 开库 → 批量提交 → 开视图 → 首帧 / Read → parse → map & insert → DB open → commit → open view → draw |
| | 导出到新文件 / Export to a new file | 快照 → 序列化 → 建文件 → 写入 → 刷新缓冲 / Snapshot → serialize → create → write → flush |

The default **workload**, not a recorded result, is 19,000 articles × 13 rows plus one root. The [entry point](../../scripts/bench/__main__.py) builds [`super_outline journeys`](../../crates/flowie-app/benches/journeys/mod.rs) once, then runs one process per selected group. No Wikipedia download, personal database or running Flowie instance is needed.

### 复现 / Reproduce

```bash
# 快速验证 / smoke only: 315 articles = 4,096 nodes, enough for cooperative page find
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --debug --articles 315 --warmup 1 --runs 2

# 中等规模 / 20,801 nodes; debug measurements are only for workflow validation
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --debug --articles 1600 --warmup 2 --runs 20

# 完整测试 / all seven actions in release mode
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --articles 19000 --warmup 2 --runs 20

# 分组测试 / select one group, same default release settings
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --focus edit
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --focus query
scripts/build-pool -j10 --min 10 -- python3 scripts/bench --focus io

# 汇总器回归 / offline aggregation checks (Python 3.11+)
scripts/build-pool --cpu-only -j1 -- python3 -m unittest scripts/bench/test_journeys.py scripts/bench/test_baseline.py
```

**读报告。** 打开命令输出目录下的 `summary.md`。先核对机器、版本、构建模式、节点数、层数、Markdown 码点数和字节数。每个动作第一次单列，接下来两轮预热不计入统计，默认再测 20 轮。P50 取中位数，P95 取从小到大第 19 个样本（20 轮时）。**总耗时来自同一轮的起止时刻，不能把各阶段的 P95 相加。** 各组首次操作不代表冷盘启动。调试构建或少于 20 轮只用于检查流程。

**测量边界。** 键入从编辑器收到一个已确认的汉字开始，不含物理按键或输入法组词。首帧包含无头 GPUI 的布局和构帧，不含显示器呈现。页内查找一次发布整批结果，扫描、调度和应用合并计时，首批结果就是最终结果。导入计至首帧。导入的 `commit` 包含复制待保存节点、同步写入新 SQLite 库和释放临时批次，不是纯 SQL 耗时，也不走桌面后台写入队列。导出止于刷新写缓冲（`flush`），不执行 `fsync`。

### Measurement contract

- **Fixture.** Reuse the seeded bilingual super-outline as four levels of plain Markdown bullets. Each article has two matching leaves, only one of which survives refinement. The report counts Unicode scalars and UTF-8 bytes of the Markdown file, including list markers. Its SHA-256 must agree across groups. Corpus generation, initial setup for edit/find, inter-action resets and checks are untimed.
- **Edit.** Start at `replace_edit_text` or `show_levels` and finish after an explicit headless GPUI draw at 1280 × 800. This elapsed time includes CPU layout and frame construction, not physical input, IME composition, GPU presentation or subsequent idle refinements. Check that the visible leaf changed, restore it, then assert the collapsed and expanded row counts separately.
- **Page find.** Start at `set_query`. After dispatch, drain the test executor until idle, then draw the result frame. Settle includes scheduling, scanning and applying rows. The complete batch appears at once; no separate first-hit or isolated scan timer is inferred. Count matching rows, not ancestors; check the first match is in the viewport. The default query returns 38,000 then 19,000 matches. Quick Jump and embedded queries are different workloads in the [desktop suite](../../crates/flowie-app/benches/super_outline.rs).
- **Files.** Each round reads the previously generated local Markdown file, inserts into a fresh tree (`insert_items` maps and applies together), saves it, opens the view and draws. Import `commit` includes cloning pending nodes, writing them synchronously to a fresh SQLite database and dropping the temporary batch. It measures more than SQL and bypasses the desktop background writer. This is a component pipeline, not OS file-picker latency or time to full interactivity. Export the in-memory tree to a new file via `BufWriter`. Large writes can bypass its buffer; `flush` is not `fsync`. Reopen SQLite to check the node count, and compare exported bytes with the source. No disk cache is purged.
- **Statistics.** A separate first observation, then discarded warm-ups, then `--runs` measurements per action. P50 is the median. P95 is the sample at one-based rank `ceil(0.95 × n)`. Each total spans start to last mark in one trace. Compute percentiles on those totals independently of stage percentiles. Do not combine action timings or treat the first observation as cold storage.
- **Audit.** In `target/bench-data/results/journeys-*/`, each selected group's JSONL starts with fixture metadata, then one array per round in execution order. Each action records `total_ns` and `phases_ns` from a monotonic clock. The [reporter](../../scripts/bench/journeys.py) rejects mismatched workloads, missing or reordered actions, invalid durations and incomplete traces. `summary.json` (`flowie.journeys.v1`) stores machine, revision, dirty flag, compiler, build, binary SHA-256, fixture and per-stage `first_ms`, `p50_ms`, `p95_ms`, `n`. Compare clean release builds on the same idle machine with matching fonts, inputs and counts. No results are copied to the release dashboard.

## Release benchmarks

Flowie tracks engine throughput, GPUI frame latency, live heap retention, and cold-process startup across four reproducible benchmark suites, storing versioned release snapshots in [`docs/dev/benchmarks.json`](benchmarks.json).

At website build time, `$FLOWIE_SITE_DIR/scripts/sync-upstream.mjs` syncs `docs/dev/benchmarks.json` into the public bilingual interactive dashboard (<https://flowie.org/dev/performance/> / <https://flowie.org/zh-cn/dev/performance/>; architectural overview at <https://flowie.org/dev/architecture/>).

## Quick commands

```bash
python3 scripts/bench/fetch.py moby-dick && cargo bench -p flowie-core --bench large_outline                  # flowie-core 13.5k-row OPML / Markdown / SQLite benchmark (scale=5)
FLOWIE_BENCH_SCALE=20 cargo bench -p flowie-core --bench large_outline                                           # 54k-row scaled core benchmark (scale=20)
cargo bench -p flowie-app --bench super_outline                                                                  # 247k-node bilingual GPUI NodePage + PageHost benchmark
python3 scripts/bench/fetch.py wikipedia && python3 scripts/bench/wikipedia.py target/bench-data/public-wiki/wiki-zh.md target/bench-data/public-wiki/wiki-en.md  # hyperfine 20-run ~100 MiB zh/en Wikipedia cold-run benchmark
cargo bench -p flowie-doc --bench sync_outline                                                                   # 20k-bullet two-outline sync through an in-memory server
python3 scripts/bench/record.py --version X.Y.Z --summary-en "…" --summary-zh "…"                                # run full suite & upsert docs/dev/benchmarks.json
python3 scripts/bench/record.py --check                                                                          # validate docs/dev/benchmarks.json schema & isLatest invariant
```

All downloaded corpora and raw run outputs live under `target/bench-data/` (git-ignored) so zero large test assets enter Git history.

## Benchmark suites

### 1. Core engine & storage (`crates/flowie-core/benches/large_outline.rs`)

- **Entrypoint**: `python3 scripts/bench/fetch.py moby-dick && cargo bench -p flowie-core --bench large_outline` (fetches `target/bench-data/moby_dick.opml` when missing; override with `FLOWIE_BENCH_OPML`, or fall back to a deterministic synthetic novel).
- **Scale**: `FLOWIE_BENCH_SCALE` defaults to `5` (~13.5k rows); release snapshots record both `scale=5` and `scale=20` (~54k rows).
- **What it measures**: `outlinemd` Wikipedia-shaped Markdown and OPML parsing, `Tree` import, undo step delta recording, full-tree flatten, SQLite batch write, move-to-Trash, permanent purge, SQLite free-page reclamation, and database file size transitions — timed with `Instant` alongside retained live heap from `flowie_bench_support::CountingAllocator`.

### 2. Desktop GPUI super-outline (`crates/flowie-app/benches/super_outline.rs`)

- **Entrypoint**: `cargo bench -p flowie-app --bench super_outline`.
- **Scale**: `FLOWIE_BENCH_ARTICLES` controls the deterministic bilingual (`en` + `zh`) synthetic `Wikipedia` outline (`1 + articles * 13` nodes: `19_000` articles = `247,001` nodes in release; `500` articles in debug).
- **What it measures**: headless GPUI windows (`NodePage` and `PageHost` + `OutlineSidebar`) with platform text shaping, `scrollmap::HeightMap`, and `CountingAllocator`:
  - Cold SQLite `Workspace::open`, initial `NodePage::new` flatten, first render, and warm render.
  - Multi-level zoom-in / zoom-out (`Home` ↔ `Wikipedia` ↔ article), deep locate near row ~246k, smooth `WheelScroll` round-trip precision, and cross-level `ZoomOrigin` viewport restoration.
  - Single-branch and bulk `247k` expand / collapse (`set_fold`, `show_levels`).
  - Incremental `Ctrl+F` (`set_query`) and async `⌘K` (`quick_find`) search, plus typing and structural edits inside active search results, and edits from outside the page (an agent, sync) to 1 and 200 rows while results are open.
  - Create / move / delete among the ~19k children of one parent, and mirroring one bullet into 50 places, then typing in it.
  - Create / move / delete, fast-path content undo & redo, incremental structural undo, and full `247k` `⌘A` block selection.
  - `[[` inline link completion keystroke frame latency vs async `QuickFind` settle, and live `{{query …}}` embedded queries.
  - Multi-line `aligned` LaTeX display math layout, active live preview, and fault-tolerant malformed edits.
  - Post-bulk-expand drag-move hit-testing (`update_drop` + `clear_drop_outside_rows` while `DisplayPos` is unindexed and off-screen heights are mid-refinement), drop-indicator frame render, and `perform_drop` reordering.
  - Virtualized ~19k-row `OutlineSidebar` open, warm render, and typing coexistence.

#### CJK scroll comparison

For an isolated UI regression check, run the [CJK sampler](../../scripts/bench/cjk_scroll.py) against a prebuilt `flowie-debug` binary. Use the same machine, build profile and font set for both revisions. From each matching checkout, set `FLOWIE_DEBUG_BIN` to that binary and `OUT_DIR` to a distinct output directory:

```bash
scripts/build-pool -j10 --min 10 --cpu-only -- python3 scripts/bench/cjk_scroll.py --bin "${FLOWIE_DEBUG_BIN:?}" --out-dir "${OUT_DIR:?}"
```

The [headless fixture](../../crates/flowie-debug/src/scroll_bench.rs) compares plain Chinese text, one tag per row and one formula per row, each with the sidebar open and closed. The sampler interleaves four runs per case by default (36 warm-up + 150 measured frames each). Check the geometry and binary hash in `summary.json`, then compare p50 and p95 **within each case**. Frame time is scroll-event dispatch plus draw, in milliseconds. It excludes presentation to a display; it does not measure FPS, browser latency or the feel of a physical trackpad. These local samples are separate from the release snapshots.

### 3. End-to-end 100 MiB Wikipedia harness (`scripts/bench/wikipedia.py`)

- **Entrypoint**: `python3 scripts/bench/fetch.py wikipedia && python3 scripts/bench/wikipedia.py target/bench-data/public-wiki/wiki-zh.md target/bench-data/public-wiki/wiki-en.md` (requires [`hyperfine`](https://github.com/sharkdp/hyperfine); builds `target/bench-data/public-wiki/wiki-{zh,en}.md` from a pinned HuggingFace Wikimedia Parquet shard via `fetch.py`, using `duckdb` directly or auto-bootstrapping through `uv`).
- **What it measures**: builds `super_outline` in `--release --locked`, prepares `zh.sqlite` and `en.sqlite` once (`super_outline wikipedia prepare`), and executes `--warmup 2 --runs 20` cold process invocations (`super_outline wikipedia run`).
- **Outputs**: writes `inputs.json` (SHA-256 digests, node/root counts, environment metadata), `wall-clock.json` (`hyperfine` timings and peak RSS), and `{zh,en}-phases.json` (median & p95 first-draw `open_ms`, `collapse_ms`, and `expand_ms`) under `target/bench-data/results/wikipedia-*/`.

### 4. Sync (`crates/flowie-doc/benches/sync_outline.rs`)

- **Entrypoint**: `cargo bench -p flowie-doc --bench sync_outline`.
- **Scale**: `FLOWIE_BENCH_SYNC_ROWS` bullets (default `20_000`; `2_000` unoptimized), in pages of 100.
- **What it measures**: two `Workspace`s, each on its own SQLite database, syncing through `flowie_sync::MemoryServer` with `sync_once` in batches of 200 (the network left out): the first sync's send and receive, saving and reopening the received outline, a 1,000-record catch-up, single edits each way, an idle round, and the live heap of one synced outline (its sync bases included) against an unsynced one. `bench-record` stores it in each snapshot's `sync` section (snapshots up to v1.2.1 have none).

## Recording pre-release snapshots

Before tagging a desktop release (`vX.Y.Z` or `vX.Y.Z-rc.N` when engine, layout, parser, or search paths changed), record a fresh snapshot on the reference Apple M4 machine under idle background load so the tagged commit already contains the updated [`docs/dev/benchmarks.json`](benchmarks.json) when `.github/workflows/release.yml` triggers the website deploy hook:

```bash
# Full release run (core s5/s20 + app + sync + hyperfine wikipedia):
python3 scripts/bench/record.py --version 1.3.0 \
  --summary-en "One-line English summary of performance-relevant changes." \
  --summary-zh "一句话概括本版本性能相关演进。"

# Optionally include local Discussion #34 user Markdown corpora:
python3 scripts/bench/record.py --version 1.3.0 \
  --discussion-zh ~/Downloads/维基语料.md \
  --discussion-en ~/Downloads/goodwiki_all.md \
  --summary-en "…" --summary-zh "…"

# Fast iteration on core, desktop and sync numbers (carries forward prior wikiPublic & wikiDiscussion):
python3 scripts/bench/record.py --version 1.3.0 --skip-wiki

# Schema & invariant check (single isLatest entry, unique versions, non-empty sections):
python3 scripts/bench/record.py --check
```

## Extending benchmarks safely

- `scripts/bench/record.py` (`parse_core_runs`, `parse_app_run` and `parse_sync_run`) parses Markdown tables emitted by `large_outline.rs`, `super_outline.rs` and `sync_outline.rs` by exact `Report::step(...)` label, or by a full-label regex (`step`) for labels that carry a count.
- Adding new `r.step(...)` lines is backward-compatible as long as existing step names stay unchanged and any temporary mutations, zoom changes, or scroll offsets are restored before subsequent sections.
- When renaming an existing tracked step or adding a new dashboard metric to `docs/dev/benchmarks.json`, update `scripts/bench/record.py` (and `$FLOWIE_SITE_DIR` chart consumers if schema keys change) in lockstep and verify with `python3 scripts/bench/record.py --check`.
### Rune 与 GPUI 对照 / Comparing Rune and GPUI

Use the same checkout and release profile for both programs. The original GPUI report and release schema are unchanged.

```sh
python3 scripts/bench/rune.py --articles 315 --warmup 0 --runs 1
python3 scripts/bench/rune.py --focus edit query io --state opened
python3 scripts/bench/rune.py --focus edit query --state imported
python3 scripts/bench/rune.py --focus structure article --state opened --runs 20
python3 scripts/bench/rune.py --markdown target/bench-data/public-wiki/wiki-zh.md
python3 scripts/bench/rune.py --markdown target/bench-data/public-wiki/wiki-en.md
python3 -m unittest scripts/bench/test_rune.py scripts/bench/test_journeys.py
```

Each group starts a new process per editor. The runner stores raw traces and a checked Markdown and JSON summary under `target/bench-data/results/rune-*`. A mismatch in input digest, row count, depth, active edit target, search hit counts or exported Markdown aborts the comparison. Local input stays on the machine. Use plain UTF-8 outlines with visible branches and at least one two-character word. For a downloaded outline both clients edit the first visible item and search for a prefix of a word below the title, extending it by one character. Flat inputs skip level changes.

- `opened` loads in-memory records into an empty undo stack. `imported` measures a real undoable Markdown import. Both require an empty pending journal before typing. Disk reads and synchronous SQLite writes are timed separately by `io`. Direct GPUI journey commands without a state retain their historical initialization, which can include pending fixture edits.
- The comparison counts Rune event dispatch through a headless frame and GPUI model actions through draw. Neither measures physical keyboard, OS composition latency or display presentation. The common counting allocator reports incremental live Rust heap after open. This excludes the input string, GPU allocations and temporary peaks.
- The first observation stands alone. The driver discards warm-up rounds, then computes median and nearest-rank P95/P99 from individual samples. The table suppresses tails below 20/100 observations. Rune-only `scroll` and `wide` measure wheel events, jumps and the widest sibling list. They have no GPUI ratio.
- Compare on an idle machine. Retain GPUI until functional, device and performance comparisons pass, including the existing full outline, synchronization and Wikipedia suites.

#### Structural edits

With a seeded outline, `structure` and `article` run matching editor commands on both hosts. The first edits a leaf on Home. The second opens the same leaf inside its 12-row article. Each host starts a fresh process for each view. The driver verifies the SHA-256 of the original text, the slot and the page length. Both editors check that the newly inserted item is on screen after the timed frame and that moving, undoing and restoring the original order all succeed. The `--markdown` runs omit these two groups because the leaf and its siblings depend on the fixture.

#### Rune keyboard dispatch

Measure Enter, moving a line down and undoing each edit on the same leaf. The first pass shows all 247,001 rows. The second zooms into its 12-row article in the same notebook. Each round checks the new row, the following sibling, the restored text and the empty pending journal and undo stack.

```sh
cargo test --locked -p flowie-rune --release --lib bench::structure::structural_edits -- --ignored --exact --nocapture --test-threads=1
```

Set `FLOWIE_BENCH_ARTICLES`, `FLOWIE_BENCH_WARMUP` and `FLOWIE_BENCH_SAMPLES` to change the defaults of 19,000 articles, one warm-up and five measured rounds per page. Set `FLOWIE_BENCH_OUTPUT` to a new file path for raw samples. Rune can process Enter inside its first frame and mount the new editor on a later frame. Keep this keyboard timing separate from the paired command measurements above. Only interpret P95 with at least 20 rounds and P99 with at least 100.
