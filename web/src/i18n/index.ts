// UI text: `t("group.key", { name: value })`. Keys are looked up in the browser's own catalogs
// first, then in the desktop app's (crates/flowie-app/locales/*.json), which the browser reuses
// but never adds keys to: the desktop's checks fail on keys its code doesn't use. The browser's
// text is one pair of files per feature, `i18n/locales/<feature>.en.json` and
// `<feature>.zh-CN.json`, whose keys sit under `web.<feature>.` (so `sync.en.json` holding
// `{"title": …}` is `t("web.sync.title")`). Same format as the desktop: nested groups, `{name}`
// placeholders, and `{ "one": …, "other": … }` plurals chosen by `count`. `npm run check` runs
// scripts/check-i18n.mjs: both languages have the same keys and placeholders, and every
// `t("web.…")` in src/ exists.
//
// English, the fallback, is in the main bundle; another language's desktop catalog is fetched
// when it is first used (before the page draws, when it is the language in use).
import { computed, signal } from "@preact/signals";
import desktopEn from "../../../crates/flowie-app/locales/en.json";

type Plural = { one?: string; other: string };
type Message = string | Plural;
type Group = { [key: string]: Message | Group };

export const locales = ["en", "zh-CN"] as const;
export type Locale = (typeof locales)[number];

/** Each language's own name (the desktop's `meta.name`), before its catalog is loaded. */
const NAMES: Record<Locale, string> = { en: "English", "zh-CN": "简体中文" };

const desktop: Record<Locale, () => Promise<Group>> = {
  en: async () => desktopEn as Group,
  "zh-CN": () => import("../../../crates/flowie-app/locales/zh-CN.json").then((m) => m.default as Group),
};

function flatten(group: Group, prefix = "", out = new Map<string, Message>()): Map<string, Message> {
  for (const [key, value] of Object.entries(group)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === "string") out.set(path, value);
    else if ("other" in value && Object.keys(value).every((k) => k === "one" || k === "other")) out.set(path, value as Plural);
    else flatten(value as Group, path, out);
  }
  return out;
}

const features = import.meta.glob<Group>("./locales/*.json", { eager: true, import: "default" });

/** The browser's own text in `code`: every `<feature>.<code>.json`, under `web.<feature>`. */
function web(code: string): Group {
  const group: Group = {};
  for (const [path, messages] of Object.entries(features)) {
    const match = /\/([\w-]+)\.([\w-]+)\.json$/.exec(path);
    if (match?.[2] === code) group[match[1]] = messages;
  }
  return { web: group };
}

const catalogs: Partial<Record<Locale, Map<string, Message>>> = {
  en: new Map([...flatten(desktopEn as Group), ...flatten(web("en"))]),
};

/** Load `code`'s catalog if it isn't yet; on failure (offline, say) its text stays English. */
async function ensure(code: Locale): Promise<void> {
  if (catalogs[code]) return;
  try {
    catalogs[code] = new Map([...flatten(await desktop[code]()), ...flatten(web(code))]);
  } catch (error) {
    console.warn(`Flowie: no ${code} text:`, error);
  }
}

const STORAGE = "flowie.locale";

function isLocale(value: string): value is Locale {
  return (locales as readonly string[]).includes(value);
}

function stored(): Locale | "" {
  try {
    const value = localStorage.getItem(STORAGE) ?? "";
    return isLocale(value) ? value : "";
  } catch {
    return "";
  }
}

function browserLocale(): Locale {
  return navigator.languages.some((l) => l.toLowerCase().startsWith("zh")) ? "zh-CN" : "en";
}

/** The chosen language, or "" to follow the browser. */
export const chosenLocale = signal<Locale | "">(stored());
const browser = signal<Locale>(browserLocale());
/** The language in use; components that call `t` re-render when it changes. */
export const locale = computed<Locale>(() => chosenLocale.value || browser.value);

/** Use `code` ("" follows the browser), once its text is loaded. */
export async function setLocale(code: Locale | ""): Promise<void> {
  await ensure(code || browser.value);
  chosenLocale.value = code;
  try {
    if (code) localStorage.setItem(STORAGE, code);
    else localStorage.removeItem(STORAGE);
  } catch {
    // Private windows may refuse storage: the choice lasts until the page closes.
  }
  document.documentElement.lang = locale.value;
}

addEventListener("languagechange", async () => {
  const code = browserLocale();
  await ensure(code);
  browser.value = code;
  document.documentElement.lang = locale.value;
});

/** The language's own name (`meta.name`), for the language picker. */
export function languageName(code: Locale): string {
  return String(catalogs[code]?.get("meta.name") ?? NAMES[code]);
}

/** The text for `key` in the current language (English, then the key itself, when missing). */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  const message = catalogs[locale.value]?.get(key) ?? catalogs.en!.get(key);
  if (message === undefined) {
    if (import.meta.env.DEV) console.warn(`Flowie: no text for ${key}`);
    return key;
  }
  const text = typeof message === "string" ? message : Number(vars.count) === 1 && message.one !== undefined ? message.one : message.other;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in vars ? String(vars[name]) : whole));
}

await ensure(locale.value);
document.documentElement.lang = locale.value;
