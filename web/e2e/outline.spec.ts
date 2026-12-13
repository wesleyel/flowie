// The outline in a browser (GPUI Canvas via gpui_web): a new outline starts with the tutorial;
// the canvas renders non-blank content; keyboard editing, slash block types, and IME composition
// work as on the desktop; and the outline survives reloads offline (OPFS + Service Worker).
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, webkit, type Page } from "@playwright/test";

interface InspectRow {
  id: string;
  text: string;
  depth: number;
  completed: boolean;
  kind: string;
}

interface InspectState {
  hasOpfs: boolean;
  macLike: boolean;
  nodeCount: number;
  zoomId: string;
  syncTitle: string;
  tutorialCount: number;
  editTarget: string | null;
  editText: string | null;
  readingMode: boolean;
  rows: InspectRow[];
}

declare global {
  interface Window {
    __flowieInspect?: () => string;
    __flowieFlush?: () => Promise<void>;
  }
}

async function inspect(page: Page): Promise<InspectState> {
  return page.evaluate(() => {
    if (typeof window.__flowieInspect !== "function") throw new Error("Flowie inspector not ready");
    return JSON.parse(window.__flowieInspect()) as InspectState;
  });
}

async function flush(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await window.__flowieFlush?.();
  });
}

async function waitForCanvasReady(page: Page): Promise<void> {
  const canvas = page.locator("canvas").first();
  await expect(canvas).toBeVisible({ timeout: 20000 });
  await page.waitForFunction(() => {
    if (typeof window.__flowieInspect !== "function") return false;
    const s = JSON.parse(window.__flowieInspect()) as InspectState;
    return s.nodeCount > 1;
  }, null, { timeout: 20000 });
  const box = await canvas.boundingBox();
  expect(box && box.width > 200 && box.height > 200).toBeTruthy();
}

/** Click the blank footer at the bottom of Home to create and focus a fresh bullet. */
async function startNewBulletAtBottom(page: Page): Promise<void> {
  const canvas = page.locator("canvas").first();
  const box = await canvas.boundingBox();
  if (!box) throw new Error("Canvas bounding box missing");
  const mod = (await inspect(page)).macLike;
  await canvas.click({ position: { x: 16, y: 120 } });
  await page.keyboard.press(mod ? "Meta+Alt+ArrowDown" : "Control+End");
  await page.waitForTimeout(100);
  await canvas.click({ position: { x: box.width / 2, y: box.height - 40 } });
  await expect.poll(async () => (await inspect(page)).editTarget).toBeTruthy();
}

/** A new outline, the tutorial left out of the way: zoomed into a fresh sibling page. */
async function openFreshPage(page: Page, url = "/"): Promise<void> {
  await page.goto(url);
  await waitForCanvasReady(page);
  await startNewBulletAtBottom(page);

  const title = `test page ${Date.now()}`;
  await page.keyboard.type(title);
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === title)).toBe(true);
  const created = (await inspect(page)).rows.find((r) => r.text === title);
  expect(created).toBeTruthy();

  await flush(page);
  await page.goto(`${url}#${created!.id}`);
  await waitForCanvasReady(page);
  await expect.poll(async () => (await inspect(page)).zoomId).toBe(created!.id);
  await page.locator("canvas").first().click();
}

test("a new outline starts with the tutorial rendered on the GPUI canvas", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/");
  await waitForCanvasReady(page);

  const state = await inspect(page);
  expect(state.rows[0]?.text).toContain("Flowie tutorial");
  expect(state.tutorialCount).toBe(1);
  // Confirm the canvas actually painted pixels (not an all-blank surface).
  const shot = await page.locator("canvas").first().screenshot();
  expect(shot.byteLength).toBeGreaterThan(2000);
  expect(errors).toEqual([]);
});

test.describe("Browser language", () => {
  test.use({ locale: "zh-CN" });

  test("System follows the browser's ordered languages without rewriting an existing outline", async ({ page }) => {
    await page.goto("/");
    await waitForCanvasReady(page);
    expect(await page.evaluate(() => navigator.languages[0])).toBe("zh-CN");
    const first = await inspect(page);
    expect(first.syncTitle).toBe("同步已关闭");
    expect(first.rows[1]?.text).toBe("快速上手");
    await flush(page);

    // Change browser preferences between launches. Skip unsupported languages,
    // then accept the first match rather than the last or navigator.language.
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "languages", { value: ["fr-FR", "en-GB", "zh-CN"] });
    });
    await page.reload();
    await waitForCanvasReady(page);
    const next = await inspect(page);
    expect(next.syncTitle).toBe("Sync is off");
    if (first.hasOpfs) {
      expect(next.tutorialCount).toBe(1);
      expect(next.rows).toEqual(first.rows);
    }
  });

  test("an empty language list uses the browser language, but an explicit app choice wins", async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "languages", { value: [] });
    });
    await page.goto("/?sandbox=1");
    await waitForCanvasReady(page);
    expect((await inspect(page)).syncTitle).toBe("同步已关闭");

    await page.goto("/?sandbox=1&lang=en");
    await waitForCanvasReady(page);
    expect((await inspect(page)).syncTitle).toBe("Sync is off");
  });
});

test("keyboard editing: Enter, Tab, Shift-Tab, slash heading, complete, undo", async ({ page }) => {
  await openFreshPage(page);
  const mod = (await inspect(page)).macLike ? "Meta" : "Control";

  await page.keyboard.type("first");
  await page.keyboard.press("Enter");
  await page.keyboard.type("second");
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "second")).toBe(true);

  await page.keyboard.press("Tab");
  await expect.poll(async () => (await inspect(page)).rows.find((r) => r.text === "second")?.depth).toBe(1);

  await page.keyboard.press("Shift+Tab");
  await expect.poll(async () => (await inspect(page)).rows.find((r) => r.text === "second")?.depth).toBe(0);

  await page.keyboard.press(`${mod}+Enter`);
  await expect.poll(async () => (await inspect(page)).rows.find((r) => r.text === "second")?.completed).toBe(true);

  await page.keyboard.press(`${mod}+z`);
  await expect.poll(async () => (await inspect(page)).rows.find((r) => r.text === "second")?.completed).toBe(false);

  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("/h1");
  await page.keyboard.press("Enter");
  await page.keyboard.type("section");
  await expect
    .poll(async () => {
      const row = (await inspect(page)).rows.find((r) => r.text === "section");
      return row?.kind;
    })
    .toBe("h1");
});

test("an input method's composition lands whole", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "composition is driven through Chromium's DevTools protocol");
  await openFreshPage(page);

  await page.keyboard.type("ime");
  await expect.poll(async () => (await inspect(page)).editText).toBe("ime");

  // The hidden IME <textarea> must follow the caret instead of staying at (0, 0).
  const firstCaretBox = await page.evaluate(() => {
    const ta = document.querySelector("textarea");
    if (!ta) return null;
    const r = ta.getBoundingClientRect();
    return { left: r.left, top: r.top, height: r.height };
  });
  expect(firstCaretBox).not.toBeNull();
  expect(firstCaretBox!.left).toBeGreaterThan(50);
  expect(firstCaretBox!.top).toBeGreaterThan(20);

  // macOS browsers fire keydown(key="t", keyCode=229, isComposing=false) before
  // compositionstart; that keystroke must not insert an extra "t" before composition.
  await page.evaluate(() => {
    const ta = document.querySelector("textarea")!;
    ta.dispatchEvent(new KeyboardEvent("keydown", { key: "t", code: "KeyT", keyCode: 229, bubbles: true, cancelable: true }));
    ta.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    ta.dispatchEvent(new CompositionEvent("compositionupdate", { data: "test", bubbles: true }));
    // Enter/Backspace during composition must not split bullets or delete text.
    ta.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", keyCode: 13, isComposing: true, bubbles: true, cancelable: true }));
    ta.dispatchEvent(new CompositionEvent("compositionend", { data: "测试", bubbles: true }));
  });
  await expect.poll(async () => (await inspect(page)).editText).toBe("ime测试");

  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "zhong", selectionStart: 5, selectionEnd: 5 });
  await cdp.send("Input.imeSetComposition", { text: "中文", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "中文" });
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "ime测试中文")).toBe(true);

  await page.keyboard.press("Enter");
  await expect
    .poll(() =>
      page.evaluate(() => {
        const ta = document.querySelector("textarea");
        return ta ? ta.getBoundingClientRect().top : 0;
      }),
    )
    .toBeGreaterThan(firstCaretBox!.top + 10);

  // Wait for SQLite writer flush + OPFS worker flush before reload.
  await page.waitForTimeout(300);
  await flush(page);
  await page.reload();
  await waitForCanvasReady(page);
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "ime测试中文")).toBe(true);
});

test("an immediate reload sends the final edit once before the leave barrier", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "Chromium fires pagehide while visible, then visibilitychange");
  await page.addInitScript(() => {
    // Record successful sends, not merely calls to the storage bridge. sessionStorage
    // survives reloading this tab; no outline bytes are saved in the trace.
    const events: string[] = [];
    window.addEventListener("pagehide", () => events.push("leave"), { capture: true });
    Worker.prototype.postMessage = new Proxy(Worker.prototype.postMessage, {
      apply(post, worker, args) {
        const result = Reflect.apply(post, worker, args);
        const msg = args[0];
        if (events.length && (msg.type === "saveDb" || msg.type === "flush")) {
          events.push(msg.type);
          sessionStorage.setItem("leave-trace", events.join(","));
        }
        return result;
      },
    });
  });
  await page.goto("/");
  await waitForCanvasReady(page);
  expect((await inspect(page)).hasOpfs).toBe(true);
  await startNewBulletAtBottom(page);
  await page.keyboard.type("last edit");
  await page.reload();
  await waitForCanvasReady(page);
  expect((await inspect(page)).rows.some((r) => r.text === "last edit")).toBe(true);
  expect(await page.evaluate(() => sessionStorage.getItem("leave-trace"))).toBe("leave,saveDb,flush");
});

test("the outline is there after a reload, and offline", async ({ page, context, browserName }, testInfo) => {
  const baseURL = testInfo.project.use.baseURL ?? "http://127.0.0.1:8799";
  if (browserName === "webkit") {
    await page.goto("/");
    await waitForCanvasReady(page);
    expect((await inspect(page)).hasOpfs).toBe(false);

    const dir = mkdtempSync(join(tmpdir(), "flowie-wk-"));
    const persistent = await webkit.launchPersistentContext(dir, { locale: "en-US" });
    try {
      const wkPage = persistent.pages()[0] ?? (await persistent.newPage());
      await openFreshPage(wkPage, `${baseURL}/`);
      await wkPage.keyboard.type("kept");
      await expect.poll(async () => (await inspect(wkPage)).rows.some((r) => r.text === "kept")).toBe(true);
      await wkPage.waitForTimeout(300);
      await flush(wkPage);
      await wkPage.reload();
      await waitForCanvasReady(wkPage);
      await expect.poll(async () => (await inspect(wkPage)).rows.some((r) => r.text === "kept")).toBe(true);

      await wkPage.evaluate(async () => {
        await navigator.serviceWorker.ready;
      });
      await wkPage.reload();
      await persistent.setOffline(true);
      await wkPage.reload();
      await waitForCanvasReady(wkPage);
      await expect.poll(async () => (await inspect(wkPage)).rows.some((r) => r.text === "kept")).toBe(true);
      await persistent.setOffline(false);
    } finally {
      await persistent.close();
      rmSync(dir, { recursive: true, force: true });
    }
    return;
  }

  await openFreshPage(page);
  await page.keyboard.type("kept");
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "kept")).toBe(true);
  await page.waitForTimeout(300);
  await flush(page);
  await page.reload();
  await waitForCanvasReady(page);
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "kept")).toBe(true);

  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.reload();
  await context.setOffline(true);
  await page.reload();
  await waitForCanvasReady(page);
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "kept")).toBe(true);
  await context.setOffline(false);
});

test("shortcuts adapt to browser user-agent (macOS UA uses Meta, Windows UA uses Ctrl)", async ({ browser }, testInfo) => {
  const baseURL = testInfo.project.use.baseURL ?? "http://127.0.0.1:8799";
  for (const [ua, macLike, mod] of [
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36", true, "Meta"],
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36", false, "Control"],
  ] as const) {
    const ctx = await browser.newContext({ userAgent: ua });
    try {
      const p = await ctx.newPage();
      await openFreshPage(p, `${baseURL}/`);
      expect((await inspect(p)).macLike).toBe(macLike);
      await p.keyboard.type("ua-item");
      await expect.poll(async () => (await inspect(p)).rows.some((r) => r.text === "ua-item")).toBe(true);
      await p.keyboard.press(`${mod}+Enter`);
      await expect.poll(async () => (await inspect(p)).rows.find((r) => r.text === "ua-item")?.completed).toBe(true);
      await p.keyboard.press(`${mod}+z`);
      await expect.poll(async () => (await inspect(p)).rows.find((r) => r.text === "ua-item")?.completed).toBe(false);
    } finally {
      await ctx.close();
    }
  }
});

test("macOS fold levels use Control+digit, and Option shortcuts match their physical key", async ({ browser }, testInfo) => {
  const baseURL = testInfo.project.use.baseURL ?? "http://127.0.0.1:8799";
  const ctx = await browser.newContext({
    userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
  });
  try {
    const p = await ctx.newPage();
    await openFreshPage(p, `${baseURL}/`);
    expect((await inspect(p)).macLike).toBe(true);
    await p.keyboard.type("level parent");
    await p.keyboard.press("Enter");
    await p.keyboard.press("Tab");
    await p.keyboard.type("level child");
    await expect.poll(async () => (await inspect(p)).rows.find((r) => r.text === "level child")?.depth).toBe(1);
    const visible = async () => (await inspect(p)).rows.some((r) => r.text === "level child");

    await p.keyboard.press("Control+1");
    await expect.poll(visible).toBe(false);
    await p.keyboard.press("Control+0");
    await expect.poll(visible).toBe(true);

    // macOS browsers report what Option composes (⌥R is "®"), not the R key, in `event.key`.
    await p.evaluate(() => {
      const init = { key: "®", code: "KeyR", metaKey: true, altKey: true, bubbles: true, cancelable: true };
      const target = document.activeElement ?? document.body;
      target.dispatchEvent(new KeyboardEvent("keydown", init));
      target.dispatchEvent(new KeyboardEvent("keyup", init));
    });
    await expect.poll(async () => (await inspect(p)).readingMode).toBe(true);
  } finally {
    await ctx.close();
  }
});

test("escape block selection, line-edge movement, and settings page round-trip", async ({ page }) => {
  await openFreshPage(page, "/");
  const mod = (await inspect(page)).macLike ? "Meta" : "Control";

  await page.keyboard.type("parent");
  await page.keyboard.press("Enter");
  await page.keyboard.type("world");
  await page.keyboard.press("Home");
  await page.keyboard.type("hello ");
  await expect.poll(async () => (await inspect(page)).editText).toBe("hello world");

  // Escape switches from text editing into block selection; Tab indents under "parent".
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await inspect(page)).editTarget).toBeNull();
  await page.keyboard.press("Tab");
  await expect.poll(async () => {
    const child = (await inspect(page)).rows.find((r) => r.text === "hello world");
    return child?.depth;
  }).toBe(1);

  // Open Settings as a full page via Mod+, and return cleanly with Escape.
  await page.keyboard.press(`${mod}+Comma`);
  await page.keyboard.type("ignored-on-settings");
  await page.keyboard.press("Escape");

  // Focus returns to the outline page and its content stays intact.
  await expect.poll(async () => {
    const rows = (await inspect(page)).rows;
    return rows.some((r) => r.text === "parent") && rows.some((r) => r.text === "hello world");
  }).toBe(true);
});
