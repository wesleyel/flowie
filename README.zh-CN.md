<p align="center">
  <img src="assets/icon.png" width="128" alt="Flowie 图标">
</p>

<h1 align="center">Flowie 大纲笔记</h1>

<p align="center">
  键盘优先的快速大纲笔记——本地优先、原生 Rust 驱动，由你掌控。
</p>

<p align="center">
  <a href="https://wesleyel.github.io/flowie/"><img src="https://img.shields.io/badge/%E5%AE%98%E7%BD%91-flowie-3557e6" alt="官网"></a>
  <a href="https://wesleyel.github.io/flowie/app/"><img src="https://img.shields.io/badge/%E7%BD%91%E9%A1%B5%E7%89%88-%E7%AB%8B%E5%8D%B3%E4%BD%93%E9%AA%8C-0EA5E9" alt="网页预览版"></a>
  <a href="docs/README.md"><img src="https://img.shields.io/badge/%E6%96%87%E6%A1%A3-%E6%8C%87%E5%8D%97%E4%B8%8E%E5%BC%80%E5%8F%91-0b7285" alt="文档"></a>
  <a href="https://github.com/wesleyel/flowie/actions/workflows/ci.yml"><img src="https://github.com/wesleyel/flowie/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/wesleyel/flowie/pkgs/container/flowie-server"><img src="https://img.shields.io/badge/ghcr.io-flowie--server-2496ED?logo=docker&logoColor=white" alt="GHCR Docker 镜像"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF-GPL--3.0--or--later-blue" alt="许可证：GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Web-lightgrey" alt="macOS、Windows、Linux 与网页版">
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <b>简体中文</b> ·
  <a href="https://wesleyel.github.io/flowie/">官网</a> ·
  <a href="https://wesleyel.github.io/flowie/app/">网页预览版</a> ·
  <a href="https://wesleyel.github.io/flowie/download.html">下载</a> ·
  <a href="docs/README.md">文档</a> ·
  <a href="https://github.com/wesleyel/flowie/discussions">社区讨论</a> ·
  <a href="CONTRIBUTING.md">参与贡献</a>
</p>

---

Flowie 把嵌套大纲、双向链接、实时 LaTeX 公式、条件搜索和 AI 助手接入放进同一个 GPU 加速的工作区。你可以进入任意条目把它当成独立页面专注书写，在不同分支间镜像同一条想法，并把所有笔记保存在自己设备的本地 SQLite 数据库中。

无需账号、没有托管云服务、没有统计追踪；需要多设备同步时，只需一个 Docker 容器即可自建 `flowie-server`。

<p align="center">
  <img src="assets/demo.gif" width="860" alt="Flowie 演示：多级缩进、行内实时公式、条目备注、缩放进入单页、斜杠菜单与双向链接">
</p>

## 为什么选择 Flowie

| | 对你意味着什么 |
|---|---|
| **本地优先存储** | 大纲、图片与历史记录保存在本地 SQLite 数据库（浏览器版存在 OPFS），无需账号、无追踪。 |
| **原生 GPU 渲染** | 基于 Rust 与 [GPUI](https://gpui.rs) 构建，只绘制屏幕可见行，上万条大纲依然流畅。 |
| **连接与复用想法** | 每个条目都是一个页面；支持 `[[` 双向链接与反向链接、多处实时镜像、日记与日历。 |
| **公式与丰富块类型** | 原生实时渲染行内 `$…$` 与独立 `$$…$$` LaTeX 公式，支持标题、待办、代码块与图片。 |
| **自建同步与开放格式** | 支持通过 [Docker (GHCR)](https://github.com/wesleyel/flowie/pkgs/container/flowie-server) 运行 `flowie-server` 按字段离线合并同步，随时导入导出 OPML / Markdown。 |
| **全键盘与 AI 协作** | 每个操作都可自定义快捷键（支持鼠标侧键），内置 [MCP](https://modelcontextprotocol.io) 服务器连接 AI 助手。 |

## 从这里开始

| 我想要…… | 从这里开始 |
|---|---|
| 直接在浏览器体验 | 打开[网页预览版](https://wesleyel.github.io/flowie/app/)——本地保存在 OPFS，支持 PWA 离线使用。 |
| 安装桌面客户端 | 在[下载页](https://wesleyel.github.io/flowie/download.html)或 GitHub Releases 获取 macOS、Windows 和 Linux 版。 |
| 用 Docker 自建同步 | 拉取 `ghcr.io/wesleyel/flowie-server` 镜像，参阅[同步与自建指南](docs/guide/sync.md)。 |
| 了解快捷键与语法 | 阅读[使用指南](docs/guide/usage.md)掌握快捷键、标记语法、搜索条件与导入导出。 |
| 连接 AI 助手 | 阅读 [MCP 配置指南](docs/guide/mcp.md)，让 Claude 等客户端读写大纲。 |
| 从源码编译或贡献代码 | 阅读[编译指南](docs/dev/building.md)、[工作区结构](docs/dev/workspace.md)与 [`CONTRIBUTING.md`](CONTRIBUTING.md)。 |

### 快速安装与运行

- **macOS（Homebrew）**：

```bash
brew install --cask wesleyel/tap/flowie
```

- **Windows 10/11（x64 预览版）与 Linux（x86_64 预览版）**：前往 [GitHub Releases](https://github.com/wesleyel/flowie/releases/latest) 或[官网下载页](https://wesleyel.github.io/flowie/download.html)下载压缩包、AppImage 或 `.tar.gz`。
- **自建同步服务器（Docker / GHCR）**：

```bash
docker compose up -d
docker compose exec flowie-server flowie-server token add laptop
```

- **从源码运行**（需要 `rust-toolchain.toml` 指定的 Rust 工具链）：

```bash
git clone https://github.com/wesleyel/flowie.git
cd flowie
cargo run -p flowie-app
```

> **App Store：** 支持 iCloud 同步的 iPhone 与 iPad 版已[上架 App Store](https://apps.apple.com/app/id6835913837)。经过签名的 Mac App Store 版待上线；在此之前，这里的桌面端、网页版与 Docker 自建同步版本均免费开源。

## 大纲再大也快

在 Apple M4 上，把 Bike 的《白鲸》大纲导入五遍，共 13,505 个条目（[benchmark](crates/flowie-core/benches/large_outline.rs)：先运行 `python3 scripts/bench/fetch.py moby-dick`，再运行 `cargo bench -p flowie-core --bench large_outline`）：

| 测试项目 | 结果 |
|---|---:|
| 导入全部 13,505 个条目 | 42 ms |
| 全部展开后排出整个大纲 | 1.3 ms |
| 存入数据库（后台进行） | 99 ms |
| 大纲占用的内存 | 9.6 MB |
| 整次导入的撤销记录 | 0.4 MB |
| 读入 6.4 MB 的 Markdown 文件 | 6 ms |

Flowie 只绘制屏幕上的行，其余每一行的高度都根据文字算出来，所以滚动之前滚动条就是准的。

## 核心功能

- **书写与整理：** 进入任意条目专注细节、退出来纵览全局，过渡动画流畅；支持缩进、折叠、拖拽、多选；用快捷键或 `/` 切换标题、待办、编号列表、引用、代码块与正文；支持备注、图片与说明，所有操作都可撤销。
- **原生数学公式：** 行内 `$…$` 与独立 `$$…$$` LaTeX 公式，基于 RaTeX 与 KaTeX 字体实时渲染，编辑时在行下方预览。
- **连接想法：** 输入 `[[` 链接到任意条目（悬停预览与反向链接）；通过镜像让同一个条目在多个位置同步更新；支持 `#标签`、`@提及` 自动补全与每天一页的日记日历。
- **查找一切：** 按 `⌘P` 跳转到任意条目、收藏页面或已存搜索，也能直接新建页面；支持短语、标签、人名、待办、标题、备注、日期与 `changed:Nd` 等筛选条件。
- **保存与分享笔记：** 导入 OPML、Markdown 与纯文本（兼容 Workflowy 导出）；导出 Markdown、保留链接与镜像的 OPML，或支持三路合并的 `.flowie` 分享包；误删条目在废纸篓保留 30 天。
- **为你定制：** 所有快捷键（含鼠标侧键）均可重新绑定；内置浅色/深色主题、强调色、简体中文与英文界面，以及分步教程。
- **与 AI 助手协作：** 在**「设置 → Agent」**开启内置 [MCP](https://modelcontextprotocol.io) 服务器，让 AI 助手读取或以可撤销方式实时修改你的大纲。

<details>
  <summary><b>分项功能演示（6 支短片）</b>—— 书写重组、公式与矢量图、双链与镜像、日记与搜索、分享合并与废纸篓、AI 与主题</summary>
  <br>
  <p align="center">
    <b>书写与结构重组</b> —— 光标感知折叠标记、代码块多行粘贴、多选移动与层级收起<br>
    <img src="assets/showcase/01-writing.gif" width="820" alt="Flowie 书写与结构重组演示">
  </p>
  <p align="center">
    <b>原生公式与矢量图表</b> —— 独立公式行下实时预览、原生 SVG 图表与全屏灯箱<br>
    <img src="assets/showcase/02-math-media.gif" width="820" alt="Flowie 实时公式预览与原生 SVG 图表演示">
  </p>
  <p align="center">
    <b>连接想法</b> —— 内部链接悬停预览卡片、反向链接与同屏实时同步镜像<br>
    <img src="assets/showcase/03-connected.gif" width="820" alt="Flowie 悬停预览、反向链接与实时镜像演示">
  </p>
  <p align="center">
    <b>日记、搜索与快捷跳转</b> —— 月度日历、多条件筛选、保存搜索与 <code>⌘P</code> 直达<br>
    <img src="assets/showcase/04-time-search.gif" width="820" alt="Flowie 日历日记、条件搜索与快捷跳转演示">
  </p>
  <p align="center">
    <b>分享合并与 30 天废纸篓</b> —— <code>.flowie</code> 分享包三路增量合并与废纸篓一键恢复<br>
    <img src="assets/showcase/05-share-safety.gif" width="820" alt="Flowie 分享包三路合并与废纸篓恢复演示">
  </p>
  <p align="center">
    <b>AI 协作与主题定制</b> —— MCP 实时批量写入、单次 <code>⌘Z</code> 一步撤销与深色主题切换<br>
    <img src="assets/showcase/06-ai-themes.gif" width="820" alt="Flowie MCP 实时编辑、一键撤销与深色主题演示">
  </p>
</details>

## 文档与贡献

- [文档总览](docs/README.md)：使用指南（快捷键与语法、同步与自建、MCP）和开发指南（编译、工作区结构、发布、版本兼容、翻译），均为英文。
- [`CONTRIBUTING.md`](CONTRIBUTING.md)：提交 PR 前要跑的检查、更新日志规则与贡献许可。
- 讨论与建议：[GitHub Discussions](https://github.com/wesleyel/flowie/discussions) · 问题反馈：[GitHub Issues](https://github.com/wesleyel/flowie/issues) · 安全漏洞：[`SECURITY.md`](SECURITY.md)
- [更新日志](CHANGELOG.zh-CN.md) · [隐私政策](https://wesleyel.github.io/flowie/privacy.html) · [使用条款](https://wesleyel.github.io/flowie/terms.html) · [`llms.txt`](https://wesleyel.github.io/flowie/llms.txt)

## 致谢与许可证

Flowie 基于 [GPUI](https://gpui.rs)、[RaTeX](https://github.com/erweixin/RaTeX)、KaTeX 字体和 [Lucide](https://lucide.dev) 图标构建。

感谢 [LINUX DO](https://linux.do) 社区的反馈与支持。

© 2026 Wesley Yang。Flowie 以 [GNU 通用公共许可证 v3.0 或更高版本](LICENSE) 授权；应用包内附有全部第三方许可证。

## Star 趋势

<a href="https://www.star-history.com/?repos=wesleyel%2Fflowie&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
 </picture>
</a>
