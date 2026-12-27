import { expect, test, type Page } from "@playwright/test";
import { assertRenderedTutorialRows } from "./tutorial-regression";

declare global {
  interface Window {
    __flowieInspect?: () => string;
    __flowieFlush?: () => Promise<void>;
  }
}

type Row = { id: string; text: string; kind: string };
type View = { rows: Row[]; zoomId: string; editTarget: string | null; editText: string | null; macLike: boolean };
type ZoomedView = { rows: Row[]; zoomTitle: string; zoomNote: string };

async function inspect(page: Page): Promise<View> {
  return page.evaluate(() => JSON.parse(window.__flowieInspect!()));
}

async function paint(page: Page) {
  await page.evaluate(() => new Promise<void>((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
}

async function open(page: Page, row: Row): Promise<ZoomedView> {
  await page.goto("/#" + row.id);
  await expect.poll(async () => (await inspect(page)).zoomId).toBe(row.id);
  await paint(page);
  const initial = await inspect(page);
  expect(initial.rows.length).toBeGreaterThan(0);
  const firstRowId = initial.rows[0]!.id;
  await expect.poll(async () => (await inspect(page)).editTarget).toBe("text:" + firstRowId);

  // Collapse caret to offset 0 of the first child row (which may wrap across visual lines)
  // before pressing ArrowUp into the zoomed header title (`Target::Text(zoomId)`), then
  // inspect the header note (`Target::Note(zoomId)`).
  const selectAll = initial.macLike ? "Meta+a" : "Control+a";
  await page.keyboard.press(selectAll);
  await page.keyboard.press("ArrowLeft");
  await page.waitForFunction(() => {
    const el = document.activeElement;
    return el instanceof HTMLTextAreaElement && el.selectionStart === 0 && el.selectionEnd === 0;
  });

  await page.keyboard.press("ArrowUp");
  await expect.poll(async () => (await inspect(page)).editTarget).toBe("text:" + row.id);
  const zoomTitle = (await inspect(page)).editText ?? "";
  expect(zoomTitle).toBe(row.text);

  await page.keyboard.press(selectAll);
  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(() => {
    const el = document.activeElement;
    return (
      el instanceof HTMLTextAreaElement &&
      el.value.length > 0 &&
      el.selectionStart === el.value.length &&
      el.selectionEnd === el.value.length
    );
  });

  await page.keyboard.press("Alt+Enter");
  await expect.poll(async () => (await inspect(page)).editTarget).toBe("note:" + row.id);
  const zoomNote = (await inspect(page)).editText ?? "";

  await page.keyboard.press("ArrowDown");
  await expect.poll(async () => (await inspect(page)).editTarget).toBe("text:" + firstRowId);
  await paint(page);
  const settled = await inspect(page);
  return { rows: settled.rows, zoomTitle, zoomNote };
}

function byPrefix(rows: Row[], prefix: string): Row {
  const row = rows.find((r) => r.text.startsWith(prefix));
  expect(row, "Missing tutorial entry: " + prefix).toBeDefined();
  return row!;
}

// Use the editor's own caret bounds to crop just the glyphs around 收藏 (and leading 提示：).
// A correct model or a nonblank canvas alone cannot detect tofu boxes.
type CellMetrics = { ink: number; x: number; y: number };

async function measureCells(page: Page, png: Buffer, edges: number[]): Promise<CellMetrics[]> {
  return page.evaluate(async ({ data, edges }) => {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const ctx = new OffscreenCanvas(image.width, image.height).getContext("2d")!;
    ctx.drawImage(image, 0, 0);
    return Array.from({ length: edges.length - 1 }, (_, i) => {
      const w = edges[i + 1] - edges[i];
      const rgba = ctx.getImageData(edges[i] - edges[0], 0, w, image.height).data;
      let ink = 0, x = 0, y = 0;
      for (let p = 0; p < w * image.height; p++) {
        if (rgba[4 * p + 1] >= 190) continue; // Exclude paper and the active-row wash.
        ink++;
        x += (p % w + 0.5) / w;
        y += Math.floor(p / w);
      }
      return { ink, x: x / Math.max(ink, 1), y: y / Math.max(ink, 1) };
    });
  }, { data: png.toString("base64"), edges });
}

async function cornerInk(page: Page, hint: Row) {
  const start = hint.text.indexOf("「收藏」");
  expect(start).toBeGreaterThan(3);
  expect(hint.text.startsWith("提示：")).toBe(true);
  await page.mouse.click(260, 603); // Final tip beneath Lab 1's live query at 1280×800.
  await expect.poll(async () => (await inspect(page)).editTarget).toBe("text:" + hint.id);
  await page.keyboard.press("Home");

  const tipEdges: number[] = [];
  let tipY = 0, tipHeight = 0;
  for (let i = 0; i <= 3; i++) {
    if (i) await page.keyboard.press("ArrowRight");
    await page.waitForFunction(({ text, index }) => {
      const el = document.activeElement;
      return el instanceof HTMLTextAreaElement && el.value === text && el.selectionStart === index;
    }, { text: hint.text, index: i });
    await paint(page);
    const rect = await page.evaluate(() => {
      const { left, top, height } = document.activeElement!.getBoundingClientRect();
      return { left, top, height };
    });
    if (i) {
      expect(rect.top).toBe(tipY);
      expect(rect.left).toBeGreaterThan(tipEdges[i - 1]);
    }
    tipEdges.push(rect.left);
    tipY = rect.top;
    tipHeight = rect.height;
  }

  for (let i = 3; i < start; i++) await page.keyboard.press("ArrowRight");
  const edges: number[] = [];
  let y = 0, height = 0;
  for (let i = 0; i <= 4; i++) {
    if (i) await page.keyboard.press("ArrowRight");
    await page.waitForFunction(({ text, index }) => {
      const el = document.activeElement;
      return el instanceof HTMLTextAreaElement && el.value === text && el.selectionStart === index;
    }, { text: hint.text, index: start + i });
    await paint(page);
    const rect = await page.evaluate(() => {
      const { left, top, height } = document.activeElement!.getBoundingClientRect();
      return { left, top, height };
    });
    if (i) {
      expect(rect.top).toBe(y);
      expect(rect.left).toBeGreaterThan(edges[i - 1]);
    }
    edges.push(rect.left);
    y = rect.top;
    height = rect.height;
  }

  // Caret is now at start + 4, so "提示：" (0..3) is free of the blinking caret.
  const tipPng = await page.screenshot({
    clip: { x: tipEdges[0], y: tipY, width: tipEdges[3] - tipEdges[0], height: tipHeight },
    scale: "css",
  });
  await test.info().attach("tutorial-cjk-prefix-glyphs", { body: tipPng, contentType: "image/png" });
  const [ti, shi, colon] = await measureCells(page, tipPng, tipEdges);
  expect(Math.min(ti.ink, shi.ink)).toBeGreaterThan(5);
  expect(colon.ink).toBeGreaterThanOrEqual(3);
  expect(
    Math.abs(ti.ink - shi.ink) > 2 || Math.abs(ti.x - shi.x) > 0.03 || Math.abs(ti.y - shi.y) > 0.3,
  ).toBe(true);
  expect(
    Math.abs(ti.ink - colon.ink) > 3 || Math.abs(ti.x - colon.x) > 0.05 || Math.abs(ti.y - colon.y) > 0.5,
  ).toBe(true);

  await page.keyboard.press("Home"); // Keep the blinking caret out of the 「收藏」 sample.
  await paint(page);
  const clip = { x: edges[0], y, width: edges[4] - edges[0], height };
  const png = await page.screenshot({ clip, scale: "css" });
  await test.info().attach("tutorial-starred-glyphs", { body: png, contentType: "image/png" });
  const [left, shou, cang, right] = await measureCells(page, png, edges);
  // Full-width 「 has ink in its upper right, 」 in its lower left.
  // Identical replacement squares have the same centroid in both cells.
  expect(Math.min(left.ink, right.ink)).toBeGreaterThan(5);
  expect(left.x - right.x).toBeGreaterThan(0.16);
  expect(right.y - left.y).toBeGreaterThan(1);
  expect(Math.min(shou.ink, cang.ink)).toBeGreaterThan(5);
  expect(
    Math.abs(shou.ink - cang.ink) > 2 || Math.abs(shou.x - cang.x) > 0.03 || Math.abs(shou.y - cang.y) > 0.3,
  ).toBe(true);
}

for (const locale of ["en-US", "zh-CN"]) {
  test.describe("Built-in tutorial / " + locale, () => {
    test.use({ locale, viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, colorScheme: "light", timezoneId: "UTC" });
    test("renders shortcut hints and dates, preserves template samples and paints corner brackets", async ({ page, browserName }) => {
      test.skip(browserName !== "chromium", "exercises the shipped Chromium GPUI canvas");
      const zh = locale === "zh-CN";
      const before = await page.evaluate(() => new Date().toISOString().slice(0, 10));
      await page.goto("/");
      await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
      const home = await inspect(page);
      const after = await page.evaluate(() => new Date().toISOString().slice(0, 10));
      await page.evaluate(() => window.__flowieFlush?.());
      expect(home.rows.map((r) => r.text).join("\n")).not.toMatch(/\{\{(?:key:|mod:|day:|global-capture|mcp-command)/);
      const tutorialLocale = zh ? "zh-CN" : "en-US";
      assertRenderedTutorialRows(home.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        contextLabel: `${locale} / home`,
      });

      const project = await open(page, byPrefix(home.rows, zh ? "项目中枢：" : "Project hub:"));
      assertRenderedTutorialRows(project.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: project.zoomTitle,
        zoomNote: project.zoomNote,
        contextLabel: `${locale} / project`,
      });
      expect(project.zoomNote).toContain(zh ? "目标：" : "Goal:");
      const deadline = byPrefix(project.rows, zh ? "首页重做与上线" : "Ship new home page");
      expect(deadline.kind).toBe("todo");
      const lab = await open(page, byPrefix(home.rows, zh ? "实验 1：" : "Lab 1:"));
      assertRenderedTutorialRows(lab.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: lab.zoomTitle,
        zoomNote: lab.zoomNote,
        contextLabel: `${locale} / lab1`,
      });
      expect(lab.rows.some((r) => r.text === "{{query is:todo is:open}}")).toBe(true);
      const tip = byPrefix(lab.rows, zh ? "提示：" : "Tip:");
      // Lab 1 saves an outline-wide query from Search & Jump, not the in-page Find bar.
      const jump = home.macLike ? "⌘K" : "Ctrl+K";
      expect(tip.text).toContain(jump);
      const coffee = byPrefix(lab.rows, zh ? "补货咖啡豆" : "Order coffee beans");
      const today = coffee.text.slice(-10);
      expect([before, after]).toContain(today); // Allow a launch straddling midnight.
      const next = new Date(today + "T00:00:00Z");
      next.setUTCDate(next.getUTCDate() + 1);
      expect(deadline.text.slice(-10)).toBe(next.toISOString().slice(0, 10));
      if (zh) {
        await cornerInk(page, tip);
        // The eighth projected task is a live result, not another literal bullet.
        await page.mouse.click(274, 405);
        await expect.poll(async () => (await inspect(page)).zoomId).toBe(deadline.id);
      }

      const template = await open(page, byPrefix(home.rows, zh ? "每日站会模板" : "Daily standup template"));
      assertRenderedTutorialRows(template.rows, {
        locale: tutorialLocale,
        allowTemplateVars: true,
        requireCjk: zh,
        zoomTitle: template.zoomTitle,
        zoomNote: template.zoomNote,
        contextLabel: `${locale} / template`,
      });
      expect(byPrefix(template.rows, "{{date}}").text).toContain("{{tomorrow}}");
      const reference = await open(page, byPrefix(home.rows, zh ? "常用速查" : "Quick reference"));
      assertRenderedTutorialRows(reference.rows, {
        locale: tutorialLocale,
        allowTemplateVars: true,
        requireCjk: zh,
        zoomTitle: reference.zoomTitle,
        zoomNote: reference.zoomNote,
        contextLabel: `${locale} / reference`,
      });
      const sample = byPrefix(reference.rows, zh ? "模板动态变量：" : "Template placeholders:");
      for (const name of ["date", "today", "tomorrow", "weekday", "time", "datetime"]) {
        expect(sample.text).toContain("`{{" + name + "}}`");
      }

      const lab3 = await open(page, byPrefix(home.rows, zh ? "实验 3：" : "Lab 3:"));
      assertRenderedTutorialRows(lab3.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: lab3.zoomTitle,
        zoomNote: lab3.zoomNote,
        contextLabel: `${locale} / lab3`,
      });
      const lab4 = await open(page, byPrefix(home.rows, zh ? "实验 4：" : "Lab 4:"));
      assertRenderedTutorialRows(lab4.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: lab4.zoomTitle,
        zoomNote: lab4.zoomNote,
        contextLabel: `${locale} / lab4`,
      });
      const notes = await open(page, byPrefix(home.rows, zh ? "读书笔记：" : "Reading notes:"));
      assertRenderedTutorialRows(notes.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: notes.zoomTitle,
        zoomNote: notes.zoomNote,
        contextLabel: `${locale} / notes`,
      });
      expect(notes.zoomNote).toContain(zh ? "瑞·达利欧" : "Ray Dalio");

      const quick = await open(page, byPrefix(home.rows, zh ? "快速上手" : "Quick start"));
      assertRenderedTutorialRows(quick.rows, {
        locale: tutorialLocale,
        allowTemplateVars: false,
        requireCjk: zh,
        zoomTitle: quick.zoomTitle,
        zoomNote: quick.zoomNote,
        contextLabel: `${locale} / quick`,
      });
      // Quick start still teaches both bindings together.
      const shortcuts = quick.rows.find((row) => row.text.includes(jump));
      expect(shortcuts?.text).toContain(home.macLike ? "⌘F" : "Ctrl+F");
      const note = quick.rows[1];
      expect(note.text).toContain(home.macLike ? "⌥Enter" : "Alt+Enter");
      await page.mouse.click(295, 171);
      await expect.poll(async () => (await inspect(page)).editTarget).toBe("text:" + note.id);
      await page.keyboard.press("End");
      await page.keyboard.press("Alt+Enter");
      await expect.poll(async () => (await inspect(page)).editTarget).toBe("note:" + note.id);
      expect((await inspect(page)).editText).toContain(zh ? "就像这条备注" : "Like this note");
    });
  });
}

// A textarea or a settled model alone cannot prove that the canvas still paints the
// folded prefix while the OS owns the marked text. Compare only within this run.
test.describe("CJK composition", () => {
  test.use({ locale: "zh-CN", viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, colorScheme: "light" });

  test("keeps bold CJK ink through composition and commit", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "drives the browser IME through CDP");
    await page.goto("/");
    await page.waitForFunction(() => window.__flowieInspect && JSON.parse(window.__flowieInspect()).rows.length > 1);
    const home = await inspect(page);
    await open(page, byPrefix(home.rows, "快速上手"));
    const raw = "**提示收藏**";
    await page.keyboard.press(home.macLike ? "Meta+a" : "Control+a");
    await page.keyboard.insertText(raw);
    await expect.poll(async () => (await inspect(page)).editText).toBe(raw);

    // Measure the four displayed cells, not the raw Markdown or the first dark
    // pixel. A glyph's side bearing is not its insertion point.
    const caret = async (key?: string) => {
      if (key) await page.keyboard.press(key);
      await paint(page);
      return page.evaluate(() => {
        const { left, top, height } = document.activeElement!.getBoundingClientRect();
        return { left, top, height };
      });
    };
    const first = await caret("Home");
    const edges = [first.left];
    for (const key of ["ArrowRight", "ArrowRight", "ArrowRight", "End"]) {
      const pos = await caret(key);
      expect(pos.top).toBe(first.top);
      expect(pos.left).toBeGreaterThan(edges.at(-1)!);
      edges.push(pos.left);
    }
    // The end of the row is inside the bold, where the caret has a foot. Step out of the bold, so
    // that the composed text is plain and the foot stays out of the ink comparison.
    await page.keyboard.press(home.macLike ? "Meta+b" : "Control+b");
    const boundary = edges[4];
    const clip = { x: first.left, y: first.top, width: 2 * (boundary - first.left), height: first.height };
    const capture = async (stage: string) => {
      await paint(page);
      const png = await page.screenshot({ clip, scale: "css" });
      await test.info().attach("ime-" + stage, { body: png, contentType: "image/png" });
      return png;
    };
    const before = await capture("before");
    // The 2px caret starts half a CSS pixel to the left of its insertion
    // point. Keep that one raster column out of the ink comparison only.
    const prefix = [...edges.slice(0, -1), boundary - 1];
    const original = await measureCells(page, before, prefix);
    expect(Math.min(...original.map((cell) => cell.ink))).toBeGreaterThan(5);
    expect(new Set(original.map((cell) => cell.ink)).size).toBeGreaterThan(1);

    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Input.imeSetComposition", { text: "收藏", selectionStart: 2, selectionEnd: 2 });
    const during = await capture("during");
    expect((await inspect(page)).editText).toBe(raw); // preedit never reaches the tree
    await cdp.send("Input.insertText", { text: "收藏" });
    await cdp.detach();
    await expect.poll(async () => (await inspect(page)).editText).toBe(raw + "收藏");
    const after = await capture("after");

    // Locate the two suffix cells using the committed caret, excluding its
    // blinking edge. A missing preedit would otherwise pass the prefix check.
    const end = await caret();
    const middle = await caret("ArrowLeft");
    expect(await caret("ArrowLeft")).toEqual({ ...first, left: boundary });
    expect(middle.left).toBeGreaterThan(boundary + 2);
    expect(end.left - 2).toBeGreaterThan(middle.left);
    expect(end.left).toBeLessThanOrEqual(first.left + clip.width);
    const suffixEdges = [first.left, boundary + 2, middle.left, end.left - 2];
    const empty = await measureCells(page, before, suffixEdges);
    expect(empty[1].ink + empty[2].ink).toBe(0);
    for (const frame of [during, after]) {
      expect(await measureCells(page, frame, prefix)).toEqual(original);
      const suffix = await measureCells(page, frame, suffixEdges);
      expect(Math.min(suffix[1].ink, suffix[2].ink)).toBeGreaterThan(5);
    }
  });
});
