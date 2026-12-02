---
layout: page
title: Downloads
description: "Install Flowie on macOS, iPhone and iPad (App Store), Windows, Linux, the browser, or self-hosted Docker (GHCR), and verify your download."
permalink: /download.html
---
{%- comment -%}
Clients are collapsible <details data-platform="…"> blocks, styled like the home page FAQ.
downloads.js fills the version table and opens the block for the visitor's system (or the
one named in the URL hash: #macos, #ios, #windows, #linux, #web, #docker).
{%- endcomment -%}

<div class="versions" id="versions">
  <h1><span lang="en">Download Flowie</span><span lang="zh-CN">下载 Flowie</span></h1>
  <p class="lead"><span lang="en">Every version, newest first. Each link downloads that package directly.</span><span lang="zh-CN">全部版本，最新的在最前面。每个链接都直接下载对应的安装包。</span></p>
  <div id="versions-table">
    <p><a href="{{ site.github_url }}/releases"><span lang="en">All versions on GitHub Releases</span><span lang="zh-CN">在 GitHub Releases 查看全部版本</span></a></p>
  </div>
</div>

<section lang="en" class="faq clients">

<details data-platform="macos" id="macos">
<summary>macOS</summary>
<p>macOS 13 or later, Apple silicon and Intel. Install with Homebrew, <code>brew install --cask wesleyel/tap/flowie</code> (update with <code>brew upgrade --cask wesleyel/tap/flowie</code>), or download the zip above and move Flowie to Applications. It is signed and notarized. A Mac App Store edition with iCloud sync is coming soon.</p>
</details>

<details data-platform="ios" id="ios">
<summary>iPhone &amp; iPad</summary>
<p>iOS and iPadOS 26 or later, with iCloud sync between your devices.</p>
<p>{% include store-button.html t=site.data.i18n.en %}</p>
</details>

<details data-platform="windows" id="windows">
<summary>Windows <span class="chip">Preview</span></summary>
<p>Windows 10 or 11, x64. Download the zip above, extract it and run <code>Flowie.exe</code>. It is portable and not code-signed; there is no ARM64 build.</p>
</details>

<details data-platform="linux" id="linux">
<summary>Linux <span class="chip">Preview</span></summary>
<p>x86_64 with glibc 2.35 or later (Ubuntu 22.04+). Download the AppImage above, make it executable and run it, or unpack the tar.gz:</p>
<pre><code>mkdir -p ~/.local
tar -xzf Flowie-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
~/.local/bin/flowie</code></pre>
<p>File dialogs need an XDG desktop portal, and Chinese, Japanese or Korean text a font such as Noto CJK. See the <a href="{{ site.github_url }}/blob/main/docs/dev/building.md#linux">Linux requirements</a> if it doesn't start.</p>
</details>

<details data-platform="web" id="web">
<summary>Browser <span class="chip">Preview</span></summary>
<p><a href="{{ '/app/' | relative_url }}">Open Flowie in your browser</a>, nothing to install. Notes stay in the browser's own storage (OPFS), work offline, and can sync with a <a href="{{ site.github_url }}/blob/main/docs/guide/sync.md">Flowie server you run yourself</a>.</p>
</details>

<details data-platform="docker" id="docker">
<summary>Sync server (Docker)</summary>
<p>A multi-arch <code>flowie-server</code> image (<code>linux/amd64</code>, <code>linux/arm64</code>) on <a href="{{ site.ghcr_url }}">GHCR</a>:</p>
<pre><code>docker run -d --name flowie-server --restart unless-stopped \
  -p 127.0.0.1:8787:8787 -v flowie-data:/data \
  ghcr.io/wesleyel/flowie-server:latest
docker exec flowie-server flowie-server token add laptop</code></pre>
<p>Or run <code>docker compose up -d</code> with the repository's <code>docker-compose.yml</code>. TLS and browser hosting are in the <a href="{{ site.github_url }}/blob/main/docs/guide/sync.md">Sync &amp; Self-Hosting guide</a>.</p>
</details>

<details>
<summary>Verify a download</summary>
<p>Each GitHub download has a <code>.sha256</code> file. From the downloads folder, run <code>shasum -a 256 -c &lt;file&gt;.sha256</code> on macOS, <code>sha256sum -c &lt;file&gt;.sha256</code> on Linux, or <code>Get-FileHash &lt;file&gt; -Algorithm SHA256</code> on Windows and compare.</p>
</details>

</section>

<section lang="zh-CN" class="faq clients">

<details data-platform="macos">
<summary>macOS</summary>
<p>macOS 13 或更高版本，支持 Apple 芯片和 Intel。用 Homebrew 安装：<code>brew install --cask wesleyel/tap/flowie</code>（更新用 <code>brew upgrade --cask wesleyel/tap/flowie</code>），或从上面的表格下载 zip，解压后移到「应用程序」。已签名并通过公证。支持 iCloud 同步的 Mac App Store 版待上线。</p>
</details>

<details data-platform="ios">
<summary>iPhone 与 iPad</summary>
<p>iOS 与 iPadOS 26 或更高版本，通过 iCloud 在设备间同步。</p>
<p>{% include store-button.html t=site.data.i18n.zh %}</p>
</details>

<details data-platform="windows">
<summary>Windows <span class="chip">预览版</span></summary>
<p>Windows 10 或 11，x64。从上面的表格下载 zip，解压后运行 <code>Flowie.exe</code>。免安装、未做代码签名，暂无 ARM64 版本。</p>
</details>

<details data-platform="linux">
<summary>Linux <span class="chip">预览版</span></summary>
<p>x86_64、glibc 2.35 及更新（Ubuntu 22.04+）。从上面的表格下载 AppImage，赋予可执行权限后运行，或解压 tar.gz：</p>
<pre><code>mkdir -p ~/.local
tar -xzf Flowie-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
~/.local/bin/flowie</code></pre>
<p>文件对话框需要 XDG 桌面门户，中日韩文字需要 Noto CJK 等字体。无法启动时参阅 <a href="{{ site.github_url }}/blob/main/docs/dev/building.md#linux">Linux 运行要求</a>。</p>
</details>

<details data-platform="web">
<summary>浏览器 <span class="chip">预览版</span></summary>
<p>无需安装，<a href="{{ '/app/' | relative_url }}">直接在浏览器中打开 Flowie</a>。笔记保存在浏览器本地存储（OPFS），可离线使用，也能连接<a href="{{ site.github_url }}/blob/main/docs/guide/sync.md">自建的 Flowie 服务器</a>同步。</p>
</details>

<details data-platform="docker">
<summary>同步服务端（Docker）</summary>
<p><code>flowie-server</code> 的多架构镜像（<code>linux/amd64</code>、<code>linux/arm64</code>）发布在 <a href="{{ site.ghcr_url }}">GHCR</a>：</p>
<pre><code>docker run -d --name flowie-server --restart unless-stopped \
  -p 127.0.0.1:8787:8787 -v flowie-data:/data \
  ghcr.io/wesleyel/flowie-server:latest
docker exec flowie-server flowie-server token add laptop</code></pre>
<p>也可以用仓库里的 <code>docker-compose.yml</code> 运行 <code>docker compose up -d</code>。HTTPS 与网页版托管见<a href="{{ site.github_url }}/blob/main/docs/guide/sync.md">同步与自建指南</a>。</p>
</details>

<details>
<summary>校验下载</summary>
<p>每个 GitHub 下载都附带 <code>.sha256</code> 文件。在下载目录中，macOS 用 <code>shasum -a 256 -c &lt;文件&gt;.sha256</code>，Linux 用 <code>sha256sum -c &lt;文件&gt;.sha256</code>，Windows 用 <code>Get-FileHash &lt;文件&gt; -Algorithm SHA256</code> 后比较。</p>
</details>

</section>

<script src="{{ '/downloads.js' | relative_url }}" defer></script>
