// The tutorial outline, from the desktop's sources (crates/flowie-app/tutorial/<locale>.md):
// added to a new outline the first time this browser opens it, and again from Help → Flowie
// Tutorial. Its `{{key:…}}`, `{{mod:…}}`, `{{today}}` and `{{mcp-command}}` placeholders are
// filled here, with this browser's keys (app/keymap.ts); the worker turns the rest into
// bullets (flowie_doc::tutorial), its picture the app icon.
import { call } from "../core/rpc";
import { locale } from "../i18n";
import { hint, modifierName } from "./keymap";

const SOURCES: Record<string, () => Promise<string>> = {
  en: () => import("../../../crates/flowie-app/tutorial/en.md?raw").then((m) => m.default),
  "zh-CN": () => import("../../../crates/flowie-app/tutorial/zh-CN.md?raw").then((m) => m.default),
};

/** This browser has added the tutorial to its outline once. */
const SEEDED = "flowie.tutorial-seeded";

function today(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
}

/** Fill the placeholders of a tutorial source; directives are left for the worker. */
export function render(source: string): string {
  return source.replace(/\{\{([^{}]+)\}\}/g, (whole, inner: string) => {
    const [kind, value] = inner.split(":", 2);
    if (kind === "key" && value) return hint(value);
    if (kind === "mod" && value) return modifierName(value);
    if (inner === "today") return today();
    if (inner === "mcp-command") return "claude mcp add flowie -- flowie mcp";
    return whole;
  });
}

async function iconBytes(): Promise<Uint8Array | undefined> {
  try {
    const response = await fetch("icon.png");
    return response.ok ? new Uint8Array(await response.arrayBuffer()) : undefined;
  } catch {
    return undefined;
  }
}

/** Add the tutorial: `seed` for a new outline (top of Home, no undo step), else at the end of
 * Home as one undo step. Returns its top bullet. */
export async function insertTutorial(seed: boolean): Promise<string> {
  const source = await (SOURCES[locale.value] ?? SOURCES.en)();
  return call("insertTutorial", { text: render(source), icon: await iconBytes(), seed });
}

/** On a new outline in this browser, add the tutorial once. */
export async function seedTutorial(): Promise<void> {
  try {
    if (localStorage.getItem(SEEDED)) return;
    localStorage.setItem(SEEDED, "1");
  } catch {
    // Storage blocked: every visit would seed again, so don't.
    return;
  }
  const home = await call("page", {});
  if (home.length === 0) await insertTutorial(true);
}
