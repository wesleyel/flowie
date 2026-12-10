# flowie-app 架构重构计划

目标：真正的长期分层，而不只是把文件搬进 crate。状态与视图分离，层与层之间只有明确的接口，没有循环依赖，没有 re-export 垫片；全仓库消除 `debug-api` feature，CI 不再为同一棵依赖树带 feature 和不带 feature 各编一遍。

图例：`[x]` 已完成，`[~]` 做了一部分（未提交或未验证），`[ ]` 未开始。

## 0. 当前状态（2026-12-10）

- 分支 `refactor/split-app-layers`（PR 38，基于 `main`），**全部提交在本地，尚未推送**。
- 已按 4-crate 方案收拢并完成本地验证：
  - `flowie-editor`：GPUI-free 纯编辑与页面模型（保留 `PageModel`、`RowPlan`、`SearchRefresh`、`DisplayPos`、`row_find` 等成果）。
  - `flowie-ui`：GPUI 底座，保留 `build_info`（`commit`、`running_version`、`compare_semver`）、`command_schema`（`SettingsTabId`、`CommandState`、`OverlayRequest`、`PaletteRequest`、`FormatMenuAllowsFormatting`）与无 feature `ui::probe`。
  - `flowie-app`：既是库也是 `flowie` 二进制与 wasm `cdylib` 入口；原 10 个 GPUI 业务 crate 与 `flowie-lint` 合并回 `crates/flowie-app/src/`（`tests/{i18n_check,store_keys,layering}.rs`），`benches/super_outline.rs` 与 `tutorial/` 归位，内部模块继续保持 5 层单向依赖；保留 `debug_hooks` 运行时表，彻底移除 `debug-api` feature 与对 `flowie-debug` 的依赖。
  - `flowie-debug`：独立调试二进制 crate（`src/main.rs` 调用 `flowie_debug::install()` 后启动 `flowie_app::shell::desktop_host::run_desktop()`），集中承载 `gpui/test-support`、`image`、`CLI_USAGE_DEBUG` 和 `flowie_debug_*` MCP 工具。
- 剩余第 5 节（`NodePage` 编辑光标/块选择/搜索/拖放/历史等剩余子系统拆进 `PageModel`）以及最后推送 PR 38 并确认远程 CI 全绿。

## 1. 已合并

- [x] PR 37：抽出 `flowie-commands`、`flowie-agent`
- [x] 早期拆分：`flowie-ui`、`flowie-services`、`flowie-outline`、`flowie-editor`（无 GPUI）

## 2. PR 38：阶段推进记录

- [x] 拆出 `flowie-settings`、`flowie-overlays`、`flowie-share` 并合并 `origin/main`（PR 37）
- [x] `flowie-editor` 接管 `DisplayPos`、`row_find`、`PageModel`、`RowPlan`、`SearchRefresh`
- [x] 4-crate 收拢与 `flowie-debug` 独立二进制重构完成并本地验证通过
- [ ] 推送并让 PR 38 的 CI 全绿（按要求，全部做完、本地测完后再推）

## 3. 4-crate 收拢与 `flowie-debug` 独立二进制（已完成）

- [x] 将 `flowie-services`、`flowie-agent`、`flowie-actions`、`flowie-page`、`flowie-commands`、`flowie-outline`、`flowie-settings`、`flowie-overlays`、`flowie-share`、`flowie-shell` 与 `flowie-lint` 合并回 `crates/flowie-app/`（`benches/super_outline.rs`、`tutorial/`、`tests/{i18n_check,store_keys,layering}.rs` 归位）
- [x] `flowie-debug` 改为独立二进制 crate（`src/main.rs` 调用 `flowie_debug::install()` 后启动 `flowie_app::shell::desktop_host::run_desktop()`），`flowie-app` 不再依赖 `flowie-debug`
- [x] 全仓库彻底移除 `debug-api` feature；保留 `flowie-app/src/debug_hooks.rs` 运行时钩子表，`CLI_USAGE_DEBUG`、`flowie_debug_*` MCP 工具与 `gpui/test-support` 留在 `flowie-debug`
- [x] `crates/flowie-app/tests/layering.rs` 同时守护 4-crate 边界与 `flowie-app` 内部 5 层模块边界（`services`/`agent`/`actions` -> `page` -> `commands`/`outline`/`settings`/`share` -> `overlays` -> `shell`/`debug_hooks`）

## 4. 内部依赖边整理（已完成）

- [x] `running_version`、`compare_semver` 与共享契约（`SettingsTabId`、`CommandState`、`OverlayRequest`、`PaletteRequest`、`FormatMenuAllowsFormatting`）下沉到 `flowie-ui`
- [x] 抽出 `page` 与 `actions` 模块，`outline` / `settings` / `share` 拍平到同一模块层，互不依赖且不依赖 `commands`
- [x] 更新 `docs/dev/workspace.md` 与 `CLAUDE.md` 测试规范（日常单测优先单进程 `cargo test -p flowie-app --lib --locked`）

## 5. NodePage 状态与视图分离（按子系统分批）

原则：`flowie-editor` 里的 `PageModel` 持有“页面显示什么”（无 GPUI，可 wasm、可单测）；`NodePage` 只留“怎么画”（ListState、高度测量、动画、弹层、Task）。计算规则写成读 `&Tree` 的纯函数，视图只负责把结果连同动画应用上去。

- [x] 显示位置索引 `DisplayPos`、行查找函数移入 `flowie-editor`（`display_pos.rs`、`row_find.rs`），旧位置搜索的 `Result<_, ()>` 改成具名错误
- [x] `PageModel`：缩放、搜索词与展开/粘住的结果、高亮词、行、显示行（含离场行）、虚拟行、位置索引、代际计数、幽灵节点、块选择；行号/显示号换算与查找、显示行拼接的簿记（离场行、虚拟行、索引）都在模型里，视图只处理动画和列表
- [x] 行拼接规划（`plan_outline_splice` → `RowPlan`）和搜索增量刷新（`search_rows_after` → `SearchRefresh`）移入 `PageModel`，`flowie-editor` 补了单元测试
- [ ] 编辑光标：把 `Edit` 拆成纯状态（目标、选区、方向、输入法标记）放进模型，布局缓存、鼠标拖选状态留在视图
- [ ] 块选择规则：`targets`、`block_ids`、`block_roots`、块范围缓存移入模型
- [ ] 搜索：查询解析、分片搜索的进度状态与视图里的 Task 分开
- [ ] 拖放目标计算（`DropTarget`）、折叠/展开、导航历史的纯规则逐个移入 `flowie-editor`
- [ ] 外部模块不再直接改 `np.model.*` 字段（`page_host`、`agent_tools`、`flowie-debug` 里的写入），改成 `NodePage` / `PageModel` 上的方法

## 6. CI 与文档跟上 4-crate 结构

- [x] `ci.yml`：路径过滤和各 `-p` 列表收拢为 4-crate，彻底移除 `--features debug-api` 构建步骤
- [x] `pages.yml` 路径过滤、`check-formats.sh` 的 `STORE_WRITERS` 收拢为 4-crate
- [x] `deny.toml` 的 `gpui-pre` wrappers 收拢为 `flowie-app` / `flowie-debug` / `flowie-ui`
- [x] `justfile`、`scripts/bench/record.py`、`scripts/bench/wikipedia.py`、`docs/dev/performance.md` 指向 `flowie-app`；`python3 scripts/bench/record.py --check` 通过
- [x] `build-web.sh` 的 `cargo about` 清单路径确认仍指向 `flowie-app`
- [x] `docs/dev/workspace.md` 与 `CLAUDE.md` 更新为 4-crate 结构与日常测试规范
- [ ] 推送并让 PR 38 CI 全绿（用户确认后再推送）
