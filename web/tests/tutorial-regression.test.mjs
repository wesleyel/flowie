import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  assertRenderedTutorialRows,
  auditTutorialPlaceholdersAndDirectives,
  auditTutorialSources,
  diagnoseBundledFontCoverage,
  loadWebFontCoverage,
} from "../e2e/tutorial-regression.ts";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = join(HERE, "../..");

test("bundled web fonts load from web/src/fonts.ts and cover corner quotes and keycap symbols", () => {
  const fonts = loadWebFontCoverage(REPO_ROOT);

  assert.ok(fonts.bootUrls.some((u) => u.includes("IBMPlexSans-Regular")));
  assert.ok(fonts.bootUrls.some((u) => u.includes("FlowieSymbols")));
  assert.ok(fonts.deferredUrls.some((u) => u.includes("LiberationMono-Regular")));

  for (const cp of [0x300c, 0x300d, 0x300e, 0x300f, 0x2318, 0x2325, 0x21e7, 0x2303, 0x2326]) {
    assert.ok(
      fonts.symbols.codepoints.has(cp),
      `FlowieSymbols.ttf missing expected U+${cp.toString(16).toUpperCase()}`,
    );
  }
});

test("en.md and zh-CN.md pass placeholder and Outline MD checks with diagnostic font stats", () => {
  const { entries } = auditTutorialSources(REPO_ROOT);
  assert.equal(entries.length, 2);

  const zh = entries.find((e) => e.locale === "zh-CN");
  assert.ok(zh);
  assert.ok(zh.bundledFontDiagnostics.bundledCovered.some((c) => c.grapheme === "「"));
  assert.ok(zh.bundledFontDiagnostics.bundledCovered.some((c) => c.grapheme === "」"));
  // Han characters and most full-width punctuation are intentionally absent from bundled files
  // and rely on runtime browser fallback (reported diagnostically, not treated as missing glyphs).
  assert.ok(zh.bundledFontDiagnostics.fallbackDependent.length > 0);
});

test("bundled-font diagnostic separates bundled glyphs from fallback-dependent CJK without false missing-glyph failures", () => {
  const fonts = loadWebFontCoverage(REPO_ROOT);
  const sample = "「保存」提示：快速上手、实验 1：《原则》（测试），支持【【链接】】；完成。";

  const diag = diagnoseBundledFontCoverage(sample, fonts);
  const coveredMap = new Map(diag.bundledCovered.map((item) => [item.grapheme, item.font]));

  assert.equal(coveredMap.get("「"), "FlowieSymbols.ttf");
  assert.equal(coveredMap.get("」"), "FlowieSymbols.ttf");
  for (const ch of ["保", "存", "、", "。", "《", "》", "【", "（", "）", "，", "：", "；"]) {
    assert.ok(
      diag.fallbackDependent.includes(ch),
      `${ch} should be diagnosed as fallback-dependent rather than silently assumed in bundled fonts`,
    );
  }

  // Row-level rendered check must NOT misjudge bundled-font CJK gaps as missing glyphs;
  // final pixel glyph verification happens in Playwright browser E2E (`cornerInk`).
  assertRenderedTutorialRows([{ text: sample }], {
    locale: "zh-CN",
    allowTemplateVars: false,
    requireCjk: true,
    contextLabel: "diagnostic-zh-sample",
  });
});

test("zh-CN UI catalog strings have valid diagnostic bundled-font coverage breakdown", () => {
  const fonts = loadWebFontCoverage(REPO_ROOT);
  const catalog = JSON.parse(readFileSync(join(REPO_ROOT, "crates/flowie-ui/locales/zh-CN.json"), "utf8"));

  const strings = [];
  const collect = (node) => {
    if (typeof node === "string") strings.push(node);
    else if (node && typeof node === "object") {
      for (const v of Object.values(node)) collect(v);
    }
  };
  collect(catalog);

  assert.ok(strings.length > 0);
  const diag = diagnoseBundledFontCoverage(strings.join("\n"), fonts);
  assert.ok(diag.totalNonAsciiGraphemes > 0);
  assert.ok(diag.fallbackDependent.length > 0);
});

test("rejects unresolved placeholders, unstripped directives, empty/non-CJK zh-CN output, while allowing valid template/query tokens", () => {
  const validTemplatePage = [
    { text: "每日站会模板——右键我选择「保存为模板」" },
    { text: "{{date}}（{{weekday}}）· 开始 {{time}} · 记录 {{datetime}} · 下次复盘 {{tomorrow}}" },
    { text: "{{query is:todo is:open}}" },
    { text: "模板动态变量：`{{date}}` / `{{today}}`、`{{tomorrow}}`" },
  ];

  assertRenderedTutorialRows(validTemplatePage, {
    locale: "zh-CN",
    allowTemplateVars: true,
    requireCjk: true,
    contextLabel: "valid-zh-template",
  });

  // Template variables must NOT leak onto ordinary non-template pages when allowTemplateVars=false.
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "实验 1：{{date}}" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        contextLabel: "unexpected-template-var",
      }),
    /unexpected brace tokens/,
  );

  // zh-CN with requireCjk must fail if localized Chinese text or full-width punctuation is missing.
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "Quick start without Chinese" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        requireCjk: true,
        contextLabel: "missing-han",
      }),
    /expected Chinese Han characters/,
  );
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "只有汉字没有全角标点" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        requireCjk: true,
        contextLabel: "missing-fullwidth-punct",
      }),
    /expected full-width CJK punctuation/,
  );

  // Zoomed views collect live zoomTitle / zoomNote alongside child rows: full-width CJK punctuation
  // in the zoomed header or note satisfies CJK punctuation checks when child rows contain Han text,
  // while missing Han in rows/title, missing full-width punctuation across the whole view, or
  // unstripped directives in zoomTitle/zoomNote must still fail.
  assertRenderedTutorialRows(
    [{ text: "摘录" }, { text: "痛苦 + 反思 = 进步" }, { text: "每次失误后写一条复盘 #想法" }],
    {
      locale: "zh-CN",
      allowTemplateVars: false,
      requireCjk: true,
      zoomTitle: "读书笔记：《原则》",
      zoomNote: "作者：瑞·达利欧。章节作条目，摘录与思考逐层缩进。",
      contextLabel: "zoomed-notes-with-header-cjk",
    },
  );
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "摘录" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        requireCjk: true,
        zoomTitle: "读书笔记: 原则",
        zoomNote: "作者: 瑞",
        contextLabel: "zoomed-missing-fullwidth-punct",
      }),
    /expected full-width CJK punctuation/,
  );
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "Quotes only in English" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        requireCjk: true,
        zoomTitle: "读书笔记：《原则》",
        contextLabel: "zoomed-english-rows",
      }),
    /expected Chinese Han characters/,
  );
  assert.throws(
    () =>
      assertRenderedTutorialRows([{ text: "摘录：" }], {
        locale: "zh-CN",
        allowTemplateVars: false,
        requireCjk: true,
        zoomTitle: "读书笔记：《原则》 [collapsed]",
        contextLabel: "zoomed-unstripped-header-directive",
      }),
    /unstripped Outline MD directives/,
  );

  for (const bad of [
    "按 {{key:find}} 搜索",
    "按住 {{mod:alt}} 点击",
    "到期 {{day:today}}",
    "呼出 {{global-capture}}",
    "运行 {{mcp-command}}",
    "未知 {{mystery-var}}",
    "未闭合 {{key:find",
    "残留指令 [collapsed]",
    "残留标记 [id:zoom]",
    "未解析链接 [示例](flowie:@zoom)",
  ]) {
    const audit = auditTutorialPlaceholdersAndDirectives(bad, { allowTemplateVars: true });
    assert.ok(
      audit.unresolvedPlaceholders.length > 0 ||
        audit.unexpectedBraces.length > 0 ||
        audit.unstrippedDirectives.length > 0,
      `Expected audit failure for: ${bad}`,
    );
    assert.throws(() =>
      assertRenderedTutorialRows([{ text: bad }], {
        locale: "zh-CN",
        allowTemplateVars: true,
        contextLabel: "bad-row",
      }),
    );
  }
});
