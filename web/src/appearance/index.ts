// Theme, accent color and content width, kept per browser (localStorage) and applied to the
// page as attributes on <html>, which styles/tokens.css turns into colors and sizes:
// `data-theme` is the theme in use ("light" or "dark", System resolved through the browser),
// `data-accent` the accent's id and `data-width` the content width. The browser's bar color
// (<meta name="theme-color">) follows the theme. Applied as soon as this module loads.
import { computed, effect, signal } from "@preact/signals";

export type ThemeMode = "system" | "light" | "dark";
export type ContentWidth = "narrow" | "medium" | "full";

/** The accent colors, the desktop's (ui/theme.rs `ACCENTS`, the macOS ones): light and dark. */
export const ACCENTS = [
  { id: "blue", light: "#007aff", dark: "#0a84ff" },
  { id: "purple", light: "#af52de", dark: "#bf5af2" },
  { id: "green", light: "#34c759", dark: "#30d158" },
  { id: "orange", light: "#ff9500", dark: "#ff9f0a" },
  { id: "pink", light: "#ff2d55", dark: "#ff375f" },
  { id: "graphite", light: "#8e8e93", dark: "#98989d" },
] as const;
export type Accent = (typeof ACCENTS)[number]["id"];

export const THEMES: ThemeMode[] = ["system", "light", "dark"];
/** In the order the shortcut steps through them. */
export const WIDTHS: ContentWidth[] = ["narrow", "medium", "full"];

/** The page background of each theme (tokens.css `--bg`), for the browser's bar. */
const BACKGROUND = { light: "#ffffff", dark: "#1e1e1e" };

interface Stored {
  theme: ThemeMode;
  accent: Accent;
  width: ContentWidth;
}

const STORAGE = "flowie.appearance";
const DEFAULTS: Stored = { theme: "system", accent: "blue", width: "full" };

function load(): Stored {
  try {
    const value = JSON.parse(localStorage.getItem(STORAGE) ?? "{}") as Partial<Stored>;
    return {
      theme: THEMES.includes(value.theme as ThemeMode) ? (value.theme as ThemeMode) : DEFAULTS.theme,
      accent: ACCENTS.some((a) => a.id === value.accent) ? (value.accent as Accent) : DEFAULTS.accent,
      width: WIDTHS.includes(value.width as ContentWidth) ? (value.width as ContentWidth) : DEFAULTS.width,
    };
  } catch {
    return { ...DEFAULTS };
  }
}

const initial = load();
export const themeMode = signal<ThemeMode>(initial.theme);
export const accent = signal<Accent>(initial.accent);
export const contentWidth = signal<ContentWidth>(initial.width);

const darkQuery = matchMedia("(prefers-color-scheme: dark)");
const systemDark = signal(darkQuery.matches);
darkQuery.addEventListener("change", (event) => (systemDark.value = event.matches));

/** Whether the page is drawn dark now. */
export const dark = computed(() => (themeMode.value === "system" ? systemDark.value : themeMode.value === "dark"));

function save(): void {
  try {
    localStorage.setItem(STORAGE, JSON.stringify({ theme: themeMode.value, accent: accent.value, width: contentWidth.value }));
  } catch {
    // Private windows may refuse storage: the choice lasts until the page closes.
  }
}

export function setThemeMode(mode: ThemeMode): void {
  themeMode.value = mode;
  save();
}

export function setAccent(id: Accent): void {
  accent.value = id;
  save();
}

export function setContentWidth(width: ContentWidth): void {
  contentWidth.value = width;
  save();
}

/** The next content width, after Full back to Narrow (⌃⌘W). */
export function cycleContentWidth(): ContentWidth {
  const next = WIDTHS[(WIDTHS.indexOf(contentWidth.value) + 1) % WIDTHS.length];
  setContentWidth(next);
  return next;
}

/** An accent's color in the theme in use. */
export function accentColor(id: Accent, inDark = dark.value): string {
  const found = ACCENTS.find((a) => a.id === id) ?? ACCENTS[0];
  return inDark ? found.dark : found.light;
}

effect(() => {
  const root = document.documentElement;
  const theme = dark.value ? "dark" : "light";
  root.dataset.theme = theme;
  root.dataset.accent = accent.value;
  root.dataset.width = contentWidth.value;
  let metas = [...document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')];
  if (!metas.length) {
    const meta = document.createElement("meta");
    meta.name = "theme-color";
    document.head.append(meta);
    metas = [meta];
  }
  for (const meta of metas) {
    meta.removeAttribute("media");
    meta.content = BACKGROUND[theme];
  }
});
