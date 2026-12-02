---
layout: page
title: "Outliner alternatives: Flowie vs Tana, Logseq, 幕布 (Mubu) and Dynalist"
description: "Looking for a Tana, Logseq, 幕布 (Mubu) or Dynalist alternative? How Flowie, a fast, local-first, open-source outliner, compares, and how to move your notes."
permalink: /alternatives.html
---
{%- comment -%}
Bilingual, like privacy.md: one <section> per language, in Markdown (markdown="1").
The home page FAQ links here. Keep each comparison fair and current; describe the other
tools by what they do well, not by faults.
{%- endcomment -%}

<section lang="en" markdown="1">

# Flowie and other outliners

Flowie is a fast, keyboard-first outliner: a native app written in Rust, with your notes in a local database, free and open source. Other outliners make different trade-offs. Here is how Flowie compares, so you can pick the one that fits.

## Flowie vs Tana

[Tana](https://tana.inc) turns notes into structured data: *supertags* give nodes fields, and live searches and AI build views from them. It runs in the cloud with an account.

Choose **Flowie** if you want a plain outline that opens instantly and works offline, with your data in a local file you own. Choose **Tana** if you want a database-like workspace with fields, views and built-in AI.

## Flowie vs Logseq

[Logseq](https://logseq.com) is an open-source outliner that keeps your notes as Markdown files, with a daily journal, block references and a knowledge graph.

Both are open source and local-first. **Flowie** is a native app with GPU rendering, so large outlines stay fast, and it adds mirrors, a command palette and native LaTeX. **Logseq** is the better fit if you want plain Markdown files, a graph view and plugins.

## Flowie vs 幕布 (Mubu)

[幕布 (Mubu)](https://mubu.com) is a popular outliner in China whose outlines turn into mind maps in one click, with cloud sync across devices.

Choose **Flowie** for local storage, an open-source app and keyboard-first editing. Choose **幕布** if mind-map views and its cloud service matter more to you.

## Flowie vs Dynalist

[Dynalist](https://dynalist.io) is a hosted outliner with rich formatting, tags, dates and a large set of keyboard shortcuts.

**Flowie** keeps everything local and open source and adds mirrors, a daily journal and native math. **Dynalist** suits you if you prefer a web service you can open from any browser.

## Moving your notes to Flowie

Export from your current outliner as OPML or Markdown (most offer one of them), then choose **File → Import…** in Flowie. Nesting is kept. [Download Flowie]({{ '/download.html' | relative_url }}) or [try it in your browser]({{ '/app/' | relative_url }}).

</section>

<section lang="zh-CN" markdown="1">

# Flowie 与其他大纲工具

Flowie 是一款快速、键盘优先的大纲笔记：用 Rust 写的原生应用，笔记保存在本地数据库里，开源免费。其他大纲工具各有取舍，下面是对比，方便你选出合适的那一款。

## Flowie 与 Tana

[Tana](https://tana.inc) 把笔记变成结构化数据：用「超级标签」给节点加字段，再由实时搜索和 AI 生成视图。它是云端服务，需要账号。

想要打开即用、能离线、数据存在自己本地文件里的纯大纲，选 **Flowie**；想要带字段、视图和内置 AI 的类数据库工作区，选 **Tana**。

## Flowie 与 Logseq

[Logseq](https://logseq.com) 是开源大纲工具，笔记以 Markdown 文件保存，带每日日记、块引用和知识图谱。

两者都开源、本地优先。**Flowie** 是 GPU 渲染的原生应用，大纲再大也流畅，还有镜像条目、命令面板和原生 LaTeX；想要纯 Markdown 文件、图谱视图和插件，**Logseq** 更合适。

## Flowie 与幕布

[幕布](https://mubu.com)是国内常用的大纲工具，大纲可以一键转成思维导图，并通过云端在多设备间同步。

看重本地存储、开源和键盘操作，选 **Flowie**；更需要思维导图和云服务，选**幕布**。

## Flowie 与 Dynalist

[Dynalist](https://dynalist.io) 是在线大纲工具，格式丰富，支持标签、日期和大量快捷键。

**Flowie** 数据全在本地、开源，还有镜像条目、每日日记和原生公式；更喜欢随时在浏览器里打开的在线服务，**Dynalist** 更合适。

## 把笔记迁移到 Flowie

在原来的大纲工具里导出 OPML 或 Markdown（多数工具至少支持其中一种），然后在 Flowie 中选择**「文件 → 导入…」**，层级会保留。[下载 Flowie]({{ '/download.html' | relative_url }})，或[直接在浏览器中试用]({{ '/app/' | relative_url }})。

</section>

<script type="application/ld+json">
{
  "@context": "https://schema.org",
  "@type": "FAQPage",
  "mainEntity": [
    { "@type": "Question", "name": "Is Flowie a Tana alternative?", "acceptedAnswer": { "@type": "Answer", "text": "Flowie is a plain, local-first outliner that opens instantly and works offline, with your data in a local file. Tana is a cloud workspace with supertags, fields, views and AI." } },
    { "@type": "Question", "name": "Is Flowie a Logseq alternative?", "acceptedAnswer": { "@type": "Answer", "text": "Both are open source and local-first. Flowie is a native, GPU-rendered app with mirrors, a command palette and native LaTeX; Logseq keeps notes as Markdown files with a graph view and plugins." } },
    { "@type": "Question", "name": "Is Flowie an alternative to 幕布 (Mubu)?", "acceptedAnswer": { "@type": "Answer", "text": "Flowie stores notes locally and is open source and keyboard-first; 幕布 (Mubu) turns outlines into mind maps and syncs through its cloud service." } },
    { "@type": "Question", "name": "Is Flowie a Dynalist alternative?", "acceptedAnswer": { "@type": "Answer", "text": "Flowie keeps everything local and open source, with mirrors, a daily journal and native math; Dynalist is a hosted outliner with rich formatting that opens from any browser." } },
    { "@type": "Question", "name": "How do I move my notes to Flowie?", "acceptedAnswer": { "@type": "Answer", "text": "Export from your current outliner as OPML or Markdown, then choose File → Import… in Flowie. Nesting is kept." } }
  ]
}
</script>
