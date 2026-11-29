// Two browsers syncing through flowie-server: the first served by `flowie-server --web`, the
// second from a plain static host under `/flowie/app/` on another origin (syncing cross-origin
// over CORS). What one adds the other gets, the joining browser leaves its untouched tutorial
// out, and the static-hosted app still opens offline once its service worker is ready.
import { expect, test, type Browser, type BrowserContext, type Page } from "@playwright/test";

async function device(browser: Browser, url: string, server: string): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext();
  const token = process.env.FLOWIE_E2E_TOKEN ?? "";
  await context.addInitScript(
    ({ server, token }) => {
      if (!localStorage.getItem("flowie.sync")) localStorage.setItem("flowie.sync", JSON.stringify({ enabled: true, server, token }));
    },
    { server, token },
  );
  const page = await context.newPage();
  await page.goto(url);
  return { context, page };
}

test("two browsers sync (including a cross-origin static subpath build), and the second leaves its tutorial out", async ({ browser, browserName }) => {
  const serverUrl = process.env.FLOWIE_E2E_SERVER ?? "http://127.0.0.1:8799";
  const staticUrl = process.env.FLOWIE_E2E_STATIC ?? "http://127.0.0.1:8798/flowie/app/";

  const { context: ctxA, page: a } = await device(browser, `${serverUrl}/`, serverUrl);
  const { context: ctxB, page: b } = await (async () => {
    await expect(a.locator(".rows li.row").first()).toContainText("Flowie tutorial");
    await a.getByPlaceholder("New bullet").fill("from a");
    await a.getByPlaceholder("New bullet").press("Enter");
    await expect(a.locator("#status")).toHaveText("up to date", { timeout: 15000 });
    return device(browser, staticUrl, serverUrl);
  })();

  try {
    await expect(b.locator(".rows li.row .text", { hasText: "from a" })).toBeVisible({ timeout: 15000 });
    await expect(b.locator(".rows li.row .text", { hasText: "Flowie tutorial" })).toHaveCount(1);

    await b.getByPlaceholder("New bullet").fill("from static host");
    await b.getByPlaceholder("New bullet").press("Enter");
    await expect(a.locator(".rows li.row .text", { hasText: "from static host" })).toBeVisible({ timeout: 40000 });

    if (browserName !== "webkit") {
      await b.evaluate(async () => {
        await navigator.serviceWorker.ready;
      });
      await b.reload();
      await ctxB.setOffline(true);
      await b.reload();
      await expect(b.locator(".rows li.row .text", { hasText: "from static host" })).toBeVisible();
      await ctxB.setOffline(false);
    }
  } finally {
    await ctxA.close();
    await ctxB.close();
  }
});
