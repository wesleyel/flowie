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

test("a clean URL resumes the saved page while clearing a link still opens Home", async ({ page }) => {
  await openFreshPage(page);
  const saved = (await inspect(page)).zoomId;
  await flush(page);
  await page.evaluate(() => history.replaceState(null, "", location.pathname));
  await page.reload();
  await waitForCanvasReady(page);
  await expect.poll(async () => (await inspect(page)).zoomId).toBe(saved);
  await page.evaluate((id) => { location.hash = id; }, saved);
  await page.evaluate(() => { location.hash = ""; });
  await expect.poll(async () => (await inspect(page)).zoomId).not.toBe(saved);
});

test("a new outline starts with the tutorial rendered on the GPUI canvas", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  // A fallback family can still paint a nonblank canvas when GPUI fails to
  // resolve the requested heading face. Catch that at startup, too.
  const missingFonts: string[] = [];
  page.on("console", (message) => {
    const text = message.text();
    if (text.includes("gpui::text_system: failed to load font")) missingFonts.push(text);
  });
  await page.goto("/");
  await waitForCanvasReady(page);

  const state = await inspect(page);
  expect(state.rows[0]?.text).toContain("Flowie tutorial");
  expect(state.tutorialCount).toBe(1);
  // Confirm the canvas actually painted pixels (not an all-blank surface).
  const shot = await page.locator("canvas").first().screenshot();
  expect(shot.byteLength).toBeGreaterThan(2000);
  expect(errors).toEqual([]);
  expect(missingFonts).toEqual([]);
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

test("a single browser insertion replaces the whole selection, including shared prefixes", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "uses Chromium's insertText and composition paths");
  await openFreshPage(page);
  const mod = (await inspect(page)).macLike ? "Meta" : "Control";
  // Wait for GPUI and its hidden mirror independently. The DOM can show
  // the intended text while the model has actually lost the selection.
  const check = async (value: string, start = value.length, end = start) => {
    await expect.poll(async () => (await inspect(page)).editText).toBe(value);
    await expect.poll(() => page.evaluate(() => {
      const el = document.activeElement;
      return el instanceof HTMLTextAreaElement ? [el.value, el.selectionStart, el.selectionEnd] : null;
    })).toEqual([value, start, end]);
  };
  const short = "Field notes";
  const full = short + " · 纸上的风景和西窗旁边的两把椅子";
  await page.keyboard.type(short);
  await check(short);
  await page.keyboard.insertText(full.slice(short.length));
  await check(full);
  await page.keyboard.press(`${mod}+a`);
  await check(full, 0, full.length);
  await page.keyboard.insertText(short);
  await check(short);

  // Select 🦀旧 backwards. Both the common two-unit scalar and the trailing
  // punctuation must survive, with the insertion point just before '!'.
  await page.keyboard.insertText("🦀旧!");
  await check(short + "🦀旧!");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("Shift+ArrowLeft");
  await check(short + "🦀旧!", short.length, short.length + 3);
  await page.keyboard.insertText("🦀新");
  await check(short + "🦀新!", short.length + 3);

  // Composition and paste have their own handlers, not a second input diff.
  await page.keyboard.press(`${mod}+a`);
  await check(short + "🦀新!", 0, short.length + 4);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: short, selectionStart: short.length, selectionEnd: short.length });
  await cdp.send("Input.insertText", { text: short });
  await check(short);
  await page.keyboard.press(`${mod}+a`);
  await check(short, 0, short.length);
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.setData("text/plain", "Field");
    document.activeElement!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await check("Field");
  // No keydown/keyup to repair a stale mirror before the next DOM edit.
  await page.keyboard.insertText("🦀");
  await check("Field🦀");
});

// The platform moves the selection independently of GPUI for system selection
// handles and keyboard gestures. The hidden textarea alone is not evidence:
// exercise the next edit and check the model or the actual filtered rows.
async function systemSelection(page: Page, text: string, start: number, end: number, deferNotification = false) {
  // Immediately after switching bullets, the model can already show the new
  // text while the mirror still contains the previous title. Only select
  // within the active field once its text is actually available to the OS.
  await expect.poll(() => page.evaluate(() => {
    const el = document.activeElement;
    return el instanceof HTMLTextAreaElement ? el.value : null;
  })).toBe(text);
  await page.evaluate(async ({ start, end, deferNotification }) => {
    const el = document.activeElement;
    if (!(el instanceof HTMLTextAreaElement)) throw new Error("Expected the active input mirror");
    await new Promise<void>((resolve) => {
      window.addEventListener("selectionchange", (event) => {
        // Exercise the ordering where the edit reaches GPUI before the queued
        // selection notification, without editing the model or faking a key.
        if (deferNotification) event.stopImmediatePropagation();
        resolve();
      }, { capture: true, once: true });
      el.setSelectionRange(start, end);
    });
  }, { start, end, deferNotification });
}

test("system selection in a bullet replaces the selected UTF-16 range, not the old caret", async ({ page }) => {
  await openFreshPage(page);
  await page.keyboard.insertText("前🦀旧后");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前🦀旧后");
  await systemSelection(page, "前🦀旧后", 1, 4);
  await page.keyboard.insertText("新");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前新后");

  await systemSelection(page, "前新后", 1, 1);
  await page.keyboard.press("x");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前x新后");
});

for (const edit of ["insert", "key", "paste", "composition"]) {
  test(`system selection before its notification reaches the editor: ${edit}`, async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "Chrome dispatches selectionchange asynchronously and supports CDP composition");
    await openFreshPage(page);
    const text = "前🦀旧后";
    await page.keyboard.insertText(text);
    await expect.poll(async () => (await inspect(page)).editText).toBe(text);
    await systemSelection(page, text, 1, 4, true);

    if (edit === "insert") {
      await page.keyboard.insertText("新");
    } else if (edit === "key") {
      await page.keyboard.press("x");
    } else if (edit === "paste") {
      await page.evaluate(() => {
        const data = new DataTransfer();
        data.setData("text/plain", "新");
        document.activeElement!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
      });
    } else {
      const cdp = await page.context().newCDPSession(page);
      await cdp.send("Input.imeSetComposition", { text: "新", selectionStart: 1, selectionEnd: 1 });
      await cdp.send("Input.insertText", { text: "新" });
    }
    const expected = edit === "key" ? "前x后" : "前新后";
    await expect.poll(async () => (await inspect(page)).editText).toBe(expected);
    await expect(page.locator("textarea")).toHaveValue(expected);
  });
}

test("system selection can return to the same offsets after a mirror refill", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "uses Chromium's asynchronous selectionchange ordering");
  await openFreshPage(page);
  await page.keyboard.insertText("前🦀旧后");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前🦀旧后");
  await systemSelection(page, "前🦀旧后", 1, 4);
  // The OS can select the just-inserted text again. Hold its notification
  // while the next GPUI paint snapshots the same offsets in a different value.
  await page.evaluate(() => {
    window.addEventListener("input", () => {
      const el = document.activeElement;
      if (!(el instanceof HTMLTextAreaElement)) throw new Error("Expected the active input mirror");
      window.addEventListener("selectionchange", (event) => event.stopImmediatePropagation(), { capture: true, once: true });
      el.setSelectionRange(1, 4);
    }, { once: true });
  });
  await page.keyboard.insertText("🦀改");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前🦀改后");
  await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  await page.keyboard.insertText("新");
  await expect.poll(async () => (await inspect(page)).editText).toBe("前新后");
  await expect(page.locator("textarea")).toHaveValue("前新后");
});

test("system selection in Find deletes only the chosen text and refreshes matches", async ({ page }) => {
  await page.goto("/");
  await waitForCanvasReady(page);
  const before = await inspect(page);
  await page.keyboard.press(before.macLike ? "Meta+f" : "Control+f");
  await page.keyboard.insertText("Qu🦀旧ick");
  await expect.poll(async () => (await inspect(page)).rows).toEqual([]);
  await systemSelection(page, "Qu🦀旧ick", 2, 5);
  await page.keyboard.press("Backspace");
  await expect.poll(async () => (await inspect(page)).rows.some((r) => r.text === "Quick start")).toBe(true);
  await expect.poll(() => page.locator("textarea").inputValue()).toBe("Quick");
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await inspect(page)).rows).toEqual(before.rows);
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

test("Escape from Find returns to the original bullet and its selection", async ({ page }) => {
  await openFreshPage(page);
  const mod = (await inspect(page)).macLike ? "Meta" : "Control";
  await page.keyboard.type("first");
  await page.keyboard.press("Enter");
  await page.keyboard.type("second");
  await expect.poll(async () => (await inspect(page)).editText).toBe("second");
  const before = await inspect(page);
  expect(before.rows.map((r) => r.text)).toEqual(["first", "second"]);
  expect(before.editTarget).toBe(`text:${before.rows[1].id}`);

  // Select "ond" backwards. Exercise the still-visible edit, a displaced
  // edit, and a zero-result search cleared by hand before closing Find.
  for (let i = 0; i < 3; i++) await page.keyboard.press("Shift+ArrowLeft");
  for (const [query, visible] of [["second", ["second"]], ["first", ["first"]], ["missing", []]] as const) {
    await page.keyboard.press(`${mod}+f`);
    await page.keyboard.type(query);
    await expect.poll(async () => (await inspect(page)).rows.map((r) => r.text)).toEqual(visible);
    if (visible.length === 0) {
      await page.keyboard.press(`${mod}+a`);
      await page.keyboard.press("Backspace");
      await expect.poll(async () => (await inspect(page)).rows).toEqual(before.rows);
    }
    await page.keyboard.press("Escape");
    await expect.poll(async () => (await inspect(page)).editTarget).toBe(before.editTarget);
    await expect.poll(async () => (await inspect(page)).rows).toEqual(before.rows);
  }

  // An inspector target alone does not prove keyboard focus or selection.
  await page.keyboard.press("x");
  await expect.poll(async () => (await inspect(page)).rows.map((r) => r.text)).toEqual(["first", "secx"]);
});

test("Find receives a trusted browser paste without clipboard-read permission", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "uses Chromium's native paste shortcut and write-only grant");
  await page.goto("/");
  await waitForCanvasReady(page);
  const mod = (await inspect(page)).macLike ? "Meta" : "Control";
  const mirror = () => page.evaluate(() => {
    const el = document.activeElement;
    return el instanceof HTMLTextAreaElement ? [el.value, el.selectionStart, el.selectionEnd] : null;
  });
  const rowIds = async () => (await inspect(page)).rows.map((r) => r.id);

  const initialCount = (await rowIds()).length;
  await page.keyboard.press(`${mod}+f`);
  await expect.poll(mirror).toEqual(["", 0, 0]);
  await page.keyboard.insertText("Quick");
  await expect.poll(mirror).toEqual(["Quick", 5, 5]);
  await expect.poll(async () => {
    const { rows } = await inspect(page);
    return rows.length < initialCount && rows.some((r) => r.text === "Quick start");
  }).toBe(true);
  const matches = await rowIds();
  await page.keyboard.insertText("zzzz");
  await expect.poll(rowIds).toEqual([]);
  await page.keyboard.press(`${mod}+a`);
  await expect.poll(mirror).toEqual(["Quickzzzz", 0, 9]);

  await page.context().grantPermissions(["clipboard-write"], { origin: new URL(page.url()).origin });
  const read = await page.evaluate(async () => (await navigator.permissions.query({ name: "clipboard-read" as PermissionName })).state);
  expect(read).not.toBe("granted");
  await page.evaluate(() => navigator.clipboard.writeText("Quick"));
  const observed = await page.evaluateHandle(() => {
    const seen = { count: 0 };
    document.addEventListener("paste", (event) => {
      if (event.isTrusted && event.target === document.activeElement && event.target instanceof HTMLTextAreaElement) seen.count++;
    }, true);
    return seen;
  });
  await page.keyboard.press(`${mod}+v`);
  await expect.poll(() => observed.evaluate((seen) => seen.count)).toBe(1);
  await expect.poll(mirror).toEqual(["Quick", 5, 5]);
  await expect.poll(rowIds).toEqual(matches);
  // No extra keydown to repair a stale mirror before the next browser edit.
  await page.keyboard.insertText(" start");
  await expect.poll(mirror).toEqual(["Quick start", 11, 11]);
  expect(await observed.evaluate((seen) => seen.count)).toBe(1);
  await observed.dispose();
});
