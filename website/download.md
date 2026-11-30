---
layout: page
title: Downloads
description: "Install Flowie on macOS, Windows, Linux, the browser, or self-hosted Docker (GHCR), verify your download, and upgrade safely."
permalink: /download.html
---

<div class="versions" id="versions">
  <h1><span lang="en">Download Flowie</span><span lang="zh-CN">下载 Flowie</span></h1>
  <p class="lead"><span lang="en">Every version, newest first. Each link downloads that package directly.</span><span lang="zh-CN">全部版本，最新的在最前面。每个链接都直接下载对应的安装包。</span></p>
  <div id="versions-table">
    <p><a href="{{ site.github_url }}/releases"><span lang="en">All versions on GitHub Releases</span><span lang="zh-CN">在 GitHub Releases 查看全部版本</span></a></p>
  </div>
</div>

<section lang="en" markdown="1">

## macOS
{: #macos}

Requires macOS 13 or later. The universal app runs on Apple silicon and Intel.

- **Homebrew**: `brew install --cask wesleyel/tap/flowie`. Use `brew upgrade --cask wesleyel/tap/flowie` to update. This cask follows the newest published version, including release candidates.
- **GitHub**: download the macOS zip from the table above, unpack it and move Flowie to Applications. Releases are signed with Developer ID and notarized, so Flowie opens directly without extra quarantine commands.
- **Mac App Store (Coming soon)**: a signed, sandboxed edition with iCloud sync and automatic updates is currently in preparation and not yet live.

## Windows (preview)
{: #windows}

On Windows 10 or 11 x64, download the Windows zip from the table above, extract it and run `Flowie.exe`. The zip is portable and doesn't need a separate Visual C++ runtime. It is not code-signed. There is no native Windows ARM64 package.

## Linux (preview)
{: #linux}

For x86_64 with glibc 2.35 or later (Ubuntu 22.04 or newer). Download the AppImage from the table above, mark it executable and run it. If your system doesn't support AppImage mounting, download the tar.gz instead:

```sh
mkdir -p ~/.local
tar -xzf Flowie-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
~/.local/bin/flowie
```

File dialogs need an XDG desktop portal; for Chinese, Japanese or Korean text, install a font such as Noto CJK. See the [Linux requirements]({{ site.github_url }}/blob/main/docs/dev/building.md#linux) if it doesn't start.

## Browser (preview)

Open [Flowie in your browser]({{ '/app/' | relative_url }}) with nothing to install: your outline stays in your browser's own storage (OPFS), works offline, can be installed as an app, and optionally syncs with a [Flowie server you run yourself]({{ site.github_url }}/blob/main/docs/guide/sync.md). You can also host the static build (`web/dist`) on any HTTPS site or serve it from `flowie-server --web`.

## Docker sync server (GHCR)
{: #docker}

Prebuilt multi-architecture images (`linux/amd64` and `linux/arm64`) for `flowie-server` are published to [GitHub Container Registry]({{ site.ghcr_url }}):

```sh
docker run -d \
  --name flowie-server \
  --restart unless-stopped \
  -p 127.0.0.1:8787:8787 \
  -v flowie-data:/data \
  ghcr.io/wesleyel/flowie-server:latest

docker exec flowie-server flowie-server token add laptop
```

Or use `docker compose up -d` with the repository's `docker-compose.yml`. See the [Sync & Self-Hosting guide]({{ site.github_url }}/blob/main/docs/guide/sync.md) for reverse-proxy TLS setup and browser hosting.

## iPhone and iPad (Coming soon)

Native iOS and iPadOS editions (iOS 26+) with iCloud sync are in development and will launch on the App Store later.

## Verify and upgrade

- The GitHub downloads each have a `.sha256` file. Run `shasum -a 256 -c <file>.sha256` on macOS or `sha256sum -c <file>.sha256` on Linux, from the downloads folder. On Windows, use `Get-FileHash <file> -Algorithm SHA256` and compare the result with the checksum file.
- **Upgrading from a 1.0 release candidate:** before updating, go to Home, clear the selection and use **File → Export as OPML**. For branches with images, select those branches and export them as a **Flowie share package** instead. Import the result into 1.0. The old database is kept separately as `flowie.sqlite.old-<timestamp>`; do not replace the new database with it.
- Notes are stored on each device and can sync through a [Flowie server you run yourself]({{ site.github_url }}/blob/main/docs/guide/sync.md) (iCloud sync will arrive with the upcoming App Store editions).

</section>

<section lang="zh-CN" markdown="1">

## macOS

需要 macOS 13 或更高版本。通用版支持 Apple 芯片和 Intel。

- **Homebrew**：运行 `brew install --cask wesleyel/tap/flowie` 安装，使用 `brew upgrade --cask wesleyel/tap/flowie` 更新。这个 cask 跟随最新发布版本，包括候选版。
- **GitHub**：从上面的表格下载 macOS 的 zip，解压后把 Flowie 移到「应用程序」即可直接打开（发布包已使用 Developer ID 签名并通过公证，无需再执行 `xattr` 命令）。
- **Mac App Store（待上线）**：经过签名、沙盒保护、支持 iCloud 同步与自动更新的 App Store 版本正在准备中，待上线后开放。

## Windows（预览）

在 Windows 10 或 11 x64 上，从上面的表格下载 Windows 的 zip，解压后运行 `Flowie.exe`。无需安装，也不需要单独安装 Visual C++ 运行库。该包未做代码签名，暂不提供原生 Windows ARM64 包。

## Linux（预览）

适用于 x86_64、glibc 2.35 及更新版本（Ubuntu 22.04 或更新版本）。从上面的表格下载 AppImage，赋予可执行权限后运行。如果系统不支持挂载 AppImage，改为下载 tar.gz：

```sh
mkdir -p ~/.local
tar -xzf Flowie-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
~/.local/bin/flowie
```

文件对话框需要 XDG 桌面门户，中日韩文字需要 Noto CJK 等字体。如果无法启动，参阅 [Linux 运行要求]({{ site.github_url }}/blob/main/docs/dev/building.md#linux)。

## 浏览器（预览）

无需安装，直接在[浏览器中打开 Flowie]({{ '/app/' | relative_url }})：大纲保存在浏览器本地存储（OPFS）中，支持离线打开与安装为应用，也可以在设置里连接到[你自己运行的 Flowie 服务器]({{ site.github_url }}/blob/main/docs/guide/sync.md)同步。你还可以把构建产物（`web/dist`）放到任意 HTTPS 静态站点上，或由 `flowie-server --web` 直接托管。

## Docker 同步服务端（GHCR）

`flowie-server` 的多架构镜像（`linux/amd64` 与 `linux/arm64`）已发布在 [GitHub Container Registry]({{ site.ghcr_url }})：

```sh
docker run -d \
  --name flowie-server \
  --restart unless-stopped \
  -p 127.0.0.1:8787:8787 \
  -v flowie-data:/data \
  ghcr.io/wesleyel/flowie-server:latest

docker exec flowie-server flowie-server token add laptop
```

也可以配合仓库中的 `docker-compose.yml` 直接运行 `docker compose up -d`。反向代理 HTTPS 配置与托管网页版说明见[同步与自建指南]({{ site.github_url }}/blob/main/docs/guide/sync.md)。

## iPhone 与 iPad（待上线）

支持 iCloud 同步的原生 iOS / iPadOS 版本（iOS 26+）正在开发中，将在后续上架 App Store。

## 校验与升级

- GitHub 下载附带 `.sha256` 文件。在下载目录中，macOS 用 `shasum -a 256 -c <文件>.sha256`，Linux 用 `sha256sum -c <文件>.sha256` 校验；Windows 用 `Get-FileHash <文件> -Algorithm SHA256`，再与校验文件里的值比较。
- **从 1.0 候选版升级：**更新前回到首页，取消选区，使用「文件 → 导出为 OPML」。需要保留图片时，选中相应分支并导出为 Flowie 分享包，再导入 1.0。旧数据库会单独保留为 `flowie.sqlite.old-<时间戳>`；不要用它覆盖新版数据库。
- 笔记保存在各自设备上，桌面版与网页版可通过[你自己运行的 Flowie 服务器]({{ site.github_url }}/blob/main/docs/guide/sync.md)同步（iCloud 同步将随待上线的 App Store 版提供）。

</section>

<script src="{{ '/downloads.js' | relative_url }}" defer></script>
