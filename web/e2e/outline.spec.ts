// The outline in a browser: a new outline starts with the tutorial; keyboard editing and slash
// block types work as on the desktop; typing with an input method lands whole; and the outline
// is still there after a reload, offline too (OPFS for the outline, the service worker for the
// page).
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, webkit, type Page } from "@playwright/test";

const rows = (page: Page) => page.locator(".rows li.row");
const text = (page: Page, value: string) => page.locator(".rows li.row .text", { hasText: value });
const mod = process.platform === "darwin" ? "Meta" : "Control";

/** A new outline, the tutorial left out of the way: zoomed into a page of our own. */
async function open(page: Page, url = "/"): Promise<void> {
  await page.goto(url);
  await expect(rows(page).first()).toContainText(/Flowie (tutorial|教程)/);
  const title = `test page ${Date.now()}`;
  await page.getByPlaceholder("New bullet").fill(title);
  await page.getByPlaceholder("New bullet").press("Enter");
  const id = await page.locator(".rows li.row", { hasText: title }).getAttribute("data-id");
  await page.goto(`${url}#${id}`);
  await expect(page.locator("#crumbs")).toContainText(title);
}

test("a new outline starts with the tutorial, starred", async ({ page }) => {
  await page.goto("/");
  await expect(rows(page).first()).toContainText("Flowie tutorial");
  await expect(page.locator("#starred")).toContainText("Flowie tutorial");
});

test("keyboard editing: Enter, Tab, Shift-Tab, slash heading, complete, undo", async ({ page }) => {
  await open(page);
  await page.getByPlaceholder("New bullet").fill("first");
  await page.getByPlaceholder("New bullet").press("Enter");
  await text(page, "first").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("second");
  await page.keyboard.press("Tab");
  await expect(page.locator(".rows li.row", { hasText: "second" })).toHaveCSS("--depth", "1");
  await page.keyboard.press("Shift+Tab");
  await expect(page.locator(".rows li.row", { hasText: "second" })).toHaveCSS("--depth", "0");
  await page.keyboard.press(`${mod}+Enter`);
  await expect(page.locator(".rows li.row", { hasText: "second" })).toHaveClass(/done/);
  await page.keyboard.press(`${mod}+z`);
  await expect(page.locator(".rows li.row", { hasText: "second" })).not.toHaveClass(/done/);

  await text(page, "second").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("/heading 1");
  await page.getByRole("option", { name: /Heading 1/ }).dispatchEvent("mousedown");
  await page.keyboard.type("section");
  await expect(page.locator(".rows li.row", { hasText: "section" })).toHaveClass(/kind-h1/);
});

test("an input method's composition lands whole", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "composition is driven through Chromium's DevTools protocol");
  await open(page);
  await page.getByPlaceholder("New bullet").fill("ime");
  await page.getByPlaceholder("New bullet").press("Enter");
  await text(page, "ime").click();
  await page.keyboard.press("End");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "zhong", selectionStart: 5, selectionEnd: 5 });
  await cdp.send("Input.imeSetComposition", { text: "中文", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "中文" });
  await page.locator("#search").click();
  await page.reload();
  await expect(text(page, "ime中文")).toBeVisible();
});

test("the outline is there after a reload, and offline", async ({ page, context, browserName }, testInfo) => {
  const baseURL = testInfo.project.use.baseURL ?? "http://127.0.0.1:8799";
  // Playwright's default WebKit context uses a non-persistent data store (Private Browsing),
  // where Safari blocks OPFS sync access handles and Flowie falls back to memory. Check that
  // fallback there, then verify real WebKit OPFS + offline reload in a persistent context.
  if (browserName === "webkit") {
    await page.goto("/");
    await expect(rows(page).first()).toContainText("Flowie tutorial");
    await expect(page.locator("#status")).toHaveAttribute("title", /in memory only/);

    const dir = mkdtempSync(join(tmpdir(), "flowie-wk-"));
    const persistent = await webkit.launchPersistentContext(dir, { locale: "en-US" });
    try {
      const wkPage = persistent.pages()[0] ?? (await persistent.newPage());
      await open(wkPage, `${baseURL}/`);
      await wkPage.getByPlaceholder("New bullet").fill("kept");
      await wkPage.getByPlaceholder("New bullet").press("Enter");
      await wkPage.reload();
      await expect(text(wkPage, "kept")).toBeVisible();
      await wkPage.evaluate(async () => {
        await navigator.serviceWorker.ready;
      });
      await wkPage.reload();
      await persistent.setOffline(true);
      await wkPage.reload();
      await expect(text(wkPage, "kept")).toBeVisible();
      await persistent.setOffline(false);
    } finally {
      await persistent.close();
      rmSync(dir, { recursive: true, force: true });
    }
    return;
  }

  await open(page);
  await page.getByPlaceholder("New bullet").fill("kept");
  await page.getByPlaceholder("New bullet").press("Enter");
  await page.reload();
  await expect(text(page, "kept")).toBeVisible();
  // The service worker has the page's files by now.
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.reload();
  await context.setOffline(true);
  await page.reload();
  await expect(text(page, "kept")).toBeVisible();
  await context.setOffline(false);
});

test("shortcuts can be rebound in Settings", async ({ page }) => {
  await open(page);
  await page.keyboard.press(`${mod}+,`);
  await page.getByRole("tab", { name: "Shortcuts" }).click();
  const row = page.locator(".keys-row", { hasText: "Today" });
  await row.locator(".keys-chip").first().click();
  await page.keyboard.press(`${mod}+Shift+j`);
  await expect(row.locator(".keys-chip").first()).toHaveText(process.platform === "darwin" ? "⇧⌘J" : "Ctrl+Shift+J");
  await page.keyboard.press("Escape");
  await page.locator("header h1").click();
  await page.keyboard.press(`${mod}+Shift+j`);
  await expect(page.locator("#crumbs")).toContainText(/\d{4}/);
});
