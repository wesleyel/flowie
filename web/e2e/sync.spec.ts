// Two browsers syncing through flowie-server (GPUI Canvas over FetchHttpClient): the first
// served by `flowie-server --web`, the second from a plain static host under `/flowie/app/`
// on another origin (syncing cross-origin over CORS). What one adds the other gets, the joining
// browser leaves its untouched tutorial out, and the static-hosted app still opens offline once
// its service worker is ready.
import { expect, test, type Browser, type BrowserContext, type Page } from "@playwright/test";

interface InspectState {
  macLike: boolean;
  nodeCount: number;
  syncTitle: string;
  tutorialCount: number;
  editTarget: string | null;
  rows: Array<{ id: string; text: string }>;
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

async function waitForReady(page: Page): Promise<void> {
  await expect(page.locator("canvas").first()).toBeVisible({ timeout: 20000 });
  await page.waitForFunction(() => {
    if (typeof window.__flowieInspect !== "function") return false;
    return (JSON.parse(window.__flowieInspect()) as InspectState).nodeCount > 1;
  }, null, { timeout: 20000 });
}

async function device(browser: Browser, url: string, server: string): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext();
  const token = process.env.FLOWIE_E2E_TOKEN ?? "";
  await context.addInitScript(
    ({ server, token }) => {
      if (!localStorage.getItem("flowie.sync")) {
        localStorage.setItem("flowie.sync", JSON.stringify({ enabled: true, server, token }));
      }
    },
    { server, token },
  );
  const page = await context.newPage();
  await page.goto(url);
  await waitForReady(page);
  return { context, page };
}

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

test("two browsers sync (including a cross-origin static subpath build), and the second leaves its tutorial out", async ({
  browser,
  browserName,
}) => {
  const serverUrl = process.env.FLOWIE_E2E_SERVER ?? "http://127.0.0.1:8799";
  const staticUrl = process.env.FLOWIE_E2E_STATIC ?? "http://127.0.0.1:8798/flowie/app/";

  const { context: ctxA, page: a } = await device(browser, `${serverUrl}/`, serverUrl);
  const { context: ctxB, page: b } = await (async () => {
    await startNewBulletAtBottom(a);
    await a.keyboard.type("from a");
    await expect.poll(async () => (await inspect(a)).rows.some((r) => r.text === "from a")).toBe(true);
    await expect
      .poll(async () => (await inspect(a)).syncTitle, { timeout: 15000 })
      .toMatch(/up to date/i);
    return device(browser, staticUrl, serverUrl);
  })();

  try {
    await expect
      .poll(async () => (await inspect(b)).rows.some((r) => r.text === "from a"), { timeout: 15000 })
      .toBe(true);
    expect((await inspect(b)).tutorialCount).toBe(1);

    await startNewBulletAtBottom(b);
    await b.keyboard.type("from static host");
    await expect.poll(async () => (await inspect(b)).rows.some((r) => r.text === "from static host")).toBe(true);
    await expect
      .poll(async () => (await inspect(a)).rows.some((r) => r.text === "from static host"), { timeout: 40000 })
      .toBe(true);

    if (browserName !== "webkit") {
      await b.waitForTimeout(300);
      await flush(b);
      await b.evaluate(async () => {
        await navigator.serviceWorker.ready;
      });
      await b.reload();
      await ctxB.setOffline(true);
      await b.reload();
      await waitForReady(b);
      await expect
        .poll(async () => (await inspect(b)).rows.some((r) => r.text === "from static host"))
        .toBe(true);
      await ctxB.setOffline(false);
    }
  } finally {
    await ctxA.close();
    await ctxB.close();
  }
});
