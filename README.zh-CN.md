<p align="center">
  <img src="assets/icon.png" width="128" alt="Flowie 图标">
</p>

<h1 align="center">Flowie 大纲笔记</h1>

<p align="center">
  键盘优先的快速大纲笔记——本地优先、原生 Rust 驱动，由你掌控。
</p>

<p align="center">
  <a href="https://flowie.org/zh-cn/"><img src="https://img.shields.io/badge/%E5%AE%98%E7%BD%91-flowie.org-3557e6" alt="官网"></a>
  <a href="https://flowie.org/app/"><img src="https://img.shields.io/badge/%E7%BD%91%E9%A1%B5%E7%89%88-%E7%AB%8B%E5%8D%B3%E4%BD%93%E9%AA%8C-0EA5E9" alt="网页预览版"></a>
  <a href="https://flowie.org/zh-cn/docs/"><img src="https://img.shields.io/badge/%E6%96%87%E6%A1%A3-%E4%B8%AD%E8%8B%B1%E5%8F%8C%E8%AF%AD-0b7285" alt="文档"></a>
  <a href="https://github.com/wesleyel/flowie/actions/workflows/ci.yml"><img src="https://github.com/wesleyel/flowie/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/wesleyel/flowie/pkgs/container/flowie-server"><img src="https://img.shields.io/badge/ghcr.io-flowie--server-2496ED?logo=docker&logoColor=white" alt="GHCR Docker 镜像"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF-GPL--3.0--or--later-blue" alt="许可证：GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-macOS%20%7C%20iOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Web-lightgrey" alt="macOS、iOS、Windows、Linux 与网页版">
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <b>简体中文</b> ·
  <a href="https://flowie.org/zh-cn/">官网</a> ·
  <a href="https://flowie.org/zh-cn/docs/">文档</a> ·
  <a href="https://flowie.org/zh-cn/changelog/">更新日志</a> ·
  <a href=".github/CONTRIBUTING.md">参与贡献</a>
</p>

---

Flowie 把嵌套大纲、双向链接、实时 LaTeX 公式、条件搜索和 AI 助手接入放进同一个 GPU 加速的工作区。你可以进入任意条目把它当成独立页面专注书写，在不同分支间镜像同一条想法，并把所有笔记保存在自己设备的本地 SQLite 数据库中。

无需账号、没有托管云服务、没有统计追踪；需要多设备同步时，只需一个 Docker 容器即可自建 `flowie-server`。

<p align="center">
  <img src="https://flowie.org/images/demo/flowie-demo-zh-CN.svg" width="860" alt="在网站改版大纲里新增待办、添加标签、减少缩进、勾选任务并折叠分支。">
</p>

## 为什么选择 Flowie

| | 对你意味着什么 |
|---|---|
| **本地优先存储** | 大纲、图片与历史记录保存在本地 SQLite 数据库（浏览器版存在 OPFS），无需账号、无追踪。 |
| **大纲性能** | 基于 Rust 和 [GPUI](https://gpui.rs) 构建。用同一份大纲[分开测键入、折叠与展开、查找和 Markdown 导入导出](docs/dev/performance.md)，也可查看[各版本基准](https://flowie.org/zh-cn/dev/performance/)。 |
| **连接与复用想法** | 每个条目都是一个页面；支持 `[[` 双向链接与反向链接、多处实时镜像、日记与日历。 |
| **公式与丰富块类型** | 原生实时渲染行内 `$…$` 与独立 `$$…$$` LaTeX 公式，支持标题、待办、代码块与图片。 |
| **自建同步与开放格式** | 支持通过 [Docker (GHCR)](https://github.com/wesleyel/flowie/pkgs/container/flowie-server) 运行 `flowie-server` 按字段离线合并同步，随时导入导出 OPML / Markdown。 |
| **全键盘与 AI 协作** | 每个操作都可自定义快捷键（支持鼠标侧键），内置 [MCP](https://modelcontextprotocol.io) 服务器连接 AI 助手。 |

## 快速安装与运行

- **Mac、iPhone 与 iPad（[App Store](https://apps.apple.com/cn/app/id6835913837)）**：一次买断（无订阅，三端通用），包含 iCloud 同步与自动更新。
- **macOS（Homebrew 开源版）**：

```bash
brew install --cask wesleyel/tap/flowie
```

如需体验 RC 候选版，请改用：

```bash
brew install --cask wesleyel/tap/flowie@rc
```

正式版与 RC 的 cask 互斥，切换时先卸载另一个 cask（请勿使用 `--zap`），并避免降级。[Homebrew 6 的 tap 信任机制](https://docs.brew.sh/Tap-Trust)：使用完整名称安装仅信任对应的 cask；若已添加 tap 并习惯使用简短名称，可先执行 `brew trust --cask wesleyel/tap/flowie`（或 `brew trust --cask wesleyel/tap/flowie@rc`）。

- **Windows 10/11（x64 预览版）与 Linux（x86_64 预览版）**：前往 [GitHub Releases](https://github.com/wesleyel/flowie/releases/latest) 或[官网下载页](https://flowie.org/zh-cn/download/)下载 Windows 安装包、AppImage 或 `.tar.gz`。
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

## 核心功能

- **书写与整理：** 进入任意条目专注细节、退出来纵览全局，过渡动画流畅；支持缩进、折叠、拖拽、多选；用快捷键或 `/` 切换标题、待办、编号列表、引用、代码块与正文；支持备注、图片与说明，所有操作都可撤销。
- **原生数学公式：** 行内 `$…$` 与独立 `$$…$$` LaTeX 公式，基于 RaTeX 与 KaTeX 字体原位渲染，仅在光标触及时展开源码。
- **连接想法：** 输入 `[[` 链接到任意条目（悬停预览与反向链接）；通过镜像让同一个条目在多个位置同步更新；支持 `#标签`、`@提及` 自动补全、`/` 模板插入与每天一页的日记日历。
- **查找一切：** 按 `⌘K` 跳转到任意条目、收藏页面或已存搜索，按 `⌘⇧K` 打开命令面板；支持短语、标签、人名、待办、标题、备注、日期与 `changed:Nd` 等筛选条件，以及 `{{query …}}` 内嵌动态查询。
- **保存与分享笔记：** 导入 OPML、Markdown 与纯文本（兼容 Workflowy 导出）；导出 Markdown、保留链接与镜像的 OPML，或支持三路合并的 `.flowie` 分享包；误删条目在废纸篓保留 30 天。
- **为你定制：** 所有快捷键（含鼠标侧键）均可重新绑定；内置浅色、深色与护眼主题、强调色、简体中文与英文界面，以及分步教程。
- **与 AI 助手协作：** 在**「设置 → Agent」**开启内置 [MCP](https://modelcontextprotocol.io) 服务器，让 AI 助手读取或以可撤销方式实时修改你的大纲。

## 致谢与许可证

Flowie 基于 [GPUI](https://gpui.rs)、[RaTeX](https://github.com/erweixin/RaTeX), KaTeX 字体和 [Lucide](https://lucide.dev) 图标构建。

感谢 [LINUX DO](https://linux.do) 社区的反馈与支持。安全漏洞报告请见 [`.github/SECURITY.md`](.github/SECURITY.md)。

© 2026 Wesley Yang。Flowie 以 [GNU 通用公共许可证 v3.0 或更高版本](LICENSE) 授权；应用包内附有全部第三方许可证。

## Star 趋势

<a href="https://www.star-history.com/?repos=wesleyel%2Fflowie&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
 </picture>
</a>
