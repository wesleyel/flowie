# 跨平台界面架构（提案）

状态：提案，尚未实施。目标是一套代码构建多个平台，各平台可以有自己的界面设计，同时彼此不耦合。

## 1. 现状

- `flowie-core`、`flowie-sync`、`flowie-doc` 不依赖 GPUI，桌面、网页、iOS 共用。
- `flowie-editor` 只有约 600 行；大部分编辑状态和交互逻辑仍在 `flowie-app/src/pages/node_page/`，和渲染写在一起。
- iOS 有两套前端：在发布的 SwiftUI 应用（`apple/`，约 1.4 万行 Swift）和 GPUI 原型。
- GPUI 原型靠 `is_compact` / `is_touch_ui` 分支改造桌面页面。分支继续增加，行渲染、外壳和浮层会越来越难改。

## 2. 原则

**共享语义，分开呈现。** 一个操作「做什么」只写一次；它「出现在哪、怎么触发、长什么样」按设备形态分别描述。

1. 按能力和形态分支，不按操作系统分支。`target_os` 只允许出现在平台适配层和程序入口。
2. 形态在运行时决定。iPad 分屏、外接键盘、浏览器窗口缩放都会在运行中改变它。
3. 能用数据描述的差异（尺寸、命令摆放）不写成代码分支；不能的（整套导航外壳）才分模块。
4. 依赖只向下。新增约束用 `layering` 测试固定，不靠约定。

## 3. 分层

```text
入口        flowie-app 各平台 main：装配 平台适配器 + 外壳
外壳        shell/surface/{desktop, compact, regular}      每种形态一套导航与工具栏
页面内容    pages/（大纲行、设置项、搜索结果）              所有形态共用，读 Metrics
组件与令牌  flowie-ui（Theme、Metrics、components）
编辑模型    flowie-editor（无 GPUI、无 IO）                 状态机、选区、折叠、历史、滚动记忆
文档与数据  flowie-doc / flowie-core / flowie-sync
平台适配    platform::{macos, windows, linux, web, ios}     实现服务接口
系统扩展    apple/ 里的 Swift（分享、控制中心、意图、CloudKit）
```

### 3.1 两个独立的轴

```rust
enum FormFactor { Compact, Regular, Desktop }          // 由可用宽度决定
struct Input { touch: bool, hardware_keyboard: bool }  // 由平台能力决定

struct Surface { form: FormFactor, input: Input }      // 每帧计算一次，向下传递
```

iPad 接键盘是 `Regular + touch + keyboard`，触屏 Windows 是 `Desktop + touch`。页面不再自己读窗口宽度或查能力表。

### 3.2 尺寸是数据

把散落在 `rows.rs`、`pages/mod.rs` 里的 `if touch { 24. } else { 18. }` 收成一个值：

```rust
struct OutlineMetrics {
    pad_x: f32, indent: f32, max_depth: u16,
    hit_target: f32,            // 触控 44，指针 18
    chevron: ChevronPolicy,     // Hover | Always
    row_menu: RowMenuTrigger,   // RightClick | LongPress
}
```

行渲染只认 `OutlineMetrics`，不知道自己跑在哪个平台。行高预测（`heights.rs`）读同一份值。

### 3.3 命令是唯一的动作来源

已有的 `CommandRegistry` 保持唯一入口。菜单栏、快捷键、键盘工具条、页面菜单、行菜单、底栏都只是它的投影：

```rust
const KEYBOARD_BAR: &[CommandId] = &["edit.outdent", "edit.indent", /* … */];
const PAGE_MENU:    &[CommandId] = &["outline.expand_level", "outline.expand_all", /* … */];
```

加一个测试：每条面向用户的命令，要么出现在至少一个触控界面上，要么在显式的「仅键盘」名单里。这样「某功能手机上用不了」会在 CI 里失败，而不是靠人发现。

### 3.4 外壳按形态分模块

```rust
trait Chrome {
    fn top_bar(&self, page: &PageModel) -> AnyElement;
    fn bottom_bar(&self, page: &PageModel) -> Option<AnyElement>;
    fn accessory_bar(&self, editing: &EditModel) -> Option<AnyElement>;
    fn present(&self, overlay: Overlay) -> Presentation;  // 桌面弹窗，手机底部抽屉
}
```

三个实现互不引用。`app_shell` 只做装配：安全区、键盘避让、页面宿主。

### 3.5 平台服务用接口隔开

`PlatformHost` 现在是一张能力表加若干方法。按职责拆成小接口，缺失的能力返回 `None`，界面据此隐藏入口：

| 接口 | macOS | iOS | Web |
|---|---|---|---|
| `Storage` | Application Support | App Group 容器 | OPFS |
| `Pickers` | 打开面板 | `UIDocumentPicker`（objc2） | `<input type=file>` |
| `Share` | 分享服务 | `UIActivityViewController` | Web Share |
| `CloudSync` | CloudKit | CloudKit | 无（自建服务器） |
| `Haptics` | 无 | `UIFeedbackGenerator` | 无 |

只有 iOS 的实现增多后，再拆出 `flowie-platform-ios` crate。

系统扩展（分享扩展、控制中心控件、App Intents、Spotlight）继续用 Swift。它们是独立进程或系统入口，和主界面用什么画无关；通过 App Group 和 `flowie-ffi` 交换数据。

## 4. 小屏触控设计

行为以现有 SwiftUI 应用为基准，它已经解决过这些问题。

| 区域 | 内容 |
|---|---|
| 顶栏 | 返回上一级（缩小一层）· 标题，点按列出祖先 · `⋯` 页面菜单 |
| 页面菜单 | 全部折叠 / 展开两级 / 全部展开 · 隐藏已完成 · 星标 · 页内搜索 · 导出与分享 |
| 底栏 | 后退 / 前进（长按列历史）· 今天 · 搜索 · 新建条目 |
| 行 | 点圆点进入；点箭头折叠；长按箭头折叠整棵子树；长按文字出行菜单；长按圆点拖动 |
| 键盘工具条 | 可横向滚动：缩进、移动、完成、备注、`/`、标签、链接、日期、加粗、撤销、收起 |
| 页面手势 | 左缘右滑后退，右缘左滑前进；拼音组词或有选区时不触发 |
| 浮层 | 手机上一律底部抽屉，菜单行高不低于 44pt |

行内左右滑动缩进暂不做，容易和后退手势、滚动冲突。

### 导航历史与滚动记忆（后续）

在 `flowie-editor` 里定义，和 SwiftUI 的 `PageEntry` 对齐：

```rust
struct PageEntry { page: PageRef, opener: Option<NodeId>, top_row: Option<NodeId>,
                   offset: f32, focus: Option<NodeId>, caret: usize }
struct PageHistory { entries: Vec<PageEntry>, index: usize }
```

桌面的后退、手机的手势、iPad 的抽屉都读这一份数据；抽屉只是 `Regular` 外壳里的一个视图。

## 5. 实施顺序

每一步单独可发布，不影响桌面。

1. `Surface` + `OutlineMetrics`，替换现有 `is_compact` / `is_touch_ui` 分支；加 `target_os` 位置检查。
2. 命令摆放表和可达性测试；顶栏、页面菜单、底栏按第 4 节重做。
3. 外壳拆成三个 `Chrome` 实现。
4. 把历史、滚动记忆、折叠级别移进 `flowie-editor`，附无界面单元测试。
5. VoiceOver：`gpui-pre` 核心已生成 AccessKit 树，`gpui-pre-ios` 没有实现 `PlatformWindow` 的 `a11y_init` / `a11y_tree_update`。在 `third_party/` vendor 该 crate，用 `UIAccessibilityElement` 实现。AccessKit 官方的 iOS 适配器还在开发中，发布后换用。
6. 系统编辑菜单（拷贝、粘贴、全选）与选区手柄。

## 6. App Store 审核与替换风险

| 项目 | 判断 |
|---|---|
| 自绘界面 | 按经验不构成拒审理由（Flutter、游戏引擎应用普遍上架）；没有查到条款原文的明确表述 |
| 私有 API | 对当前模拟器二进制做符号扫描，未见 `CGS*` / `SLS*` / `CAChameleon`；归档的真机二进制需再扫一次 |
| UIScene 生命周期 | iOS 27 SDK 起必需；`gpui-pre-ios` 已实现 scene delegate |
| SDK 版本 | 上传需 iOS 26 SDK；2027 年 4 月起需 iOS 27 SDK |
| 隐私清单、图标、设备族 | 原型包里都没有，送审前必须补；清单可沿用 `appstore/macos/PrivacyInfo.xcprivacy` |
| 文本交互残缺 | 实际风险最高的审核点：没有系统拷贝粘贴菜单和选区手柄，审核员可能按功能不完整处理 |
| VoiceOver | 无障碍标签目前自愿填写，不能声称支持 VoiceOver；对现有用户是倒退 |

比审核更大的风险是**替换现有应用**：GPUI 版若沿用 `flowie.spokey.cn`，现有用户会失去分享扩展、控制中心控件、快捷指令、Spotlight、Handoff、iPad 多窗口和 iCloud 同步；并且原型把数据库放在 Application Support，现有数据在 App Group 容器里，升级后会看到一个空大纲。

### 替换前的门槛

- [ ] 读写现有 App Group 里的数据库，并通过升级测试
- [ ] iCloud 同步可用
- [ ] 分享扩展和控制中心控件仍然工作
- [ ] VoiceOver 能完成浏览、编辑、搜索
- [ ] 系统编辑菜单和中文输入在真机上可用
- [ ] 真机归档通过符号扫描和 App Store Connect 校验，经 TestFlight 试用

达标前，SwiftUI 应用继续发布，GPUI 版用独立的 bundle id 试验。

## 参考

- [Apple：SDK 最低要求](https://developer.apple.com/news/upcoming-requirements/?id=02212025a)
- [App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)
- [AccessKit](https://github.com/AccessKit/accesskit) 与 [AccessKit iOS 项目](https://nlnet.nl/project/AccessKit-iOS/)
