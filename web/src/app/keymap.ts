// The browser's shortcuts, one table for the page's commands, the rows' keys, the command
// menu, Settings → Shortcuts and the tutorial's `{{key:…}}` hints. Ids, groups, labels
// (`shortcut.<id>` and `group.<group>` in the desktop catalog) and default keys follow the
// desktop's (crates/flowie-app/src/app/keymap.rs), in its notation: "cmd-shift-d" (⌘ on
// macOS, `cmd` stands for Ctrl in `primary` keys elsewhere), "mouse-back". Where a browser
// keeps a desktop key for itself (see `RESERVED`), the browser gets another.
//
// Rebound keys are kept per browser (localStorage `flowie.keys`, `{id: [keys]}`, the shape of
// the desktop's `keys` setting); an id's keys replace all its defaults.
import { computed, signal } from "@preact/signals";
import { t } from "../i18n";

export const isMac = /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);

export type Group = "editing" | "formatting" | "outline" | "navigation" | "search" | "app";
export const GROUPS: Group[] = ["editing", "formatting", "outline", "navigation", "search", "app"];

export interface Binding {
  id: string;
  group: Group;
  mac: string[];
  other: string[];
  /** Listed in Settings and the command menu: the browser has the command. Others are here
   * for the tutorial's hints only. */
  web: boolean;
  /** The label's i18n key, when it isn't the desktop's `shortcut.<id>`. */
  label?: string;
}

/** ⌘ on macOS, Ctrl elsewhere. */
const primary = (keys: string) => ({ mac: [`cmd-${keys}`], other: [`ctrl-${keys}`] });
const keys = (mac: string | string[], other: string | string[]) => ({
  mac: (Array.isArray(mac) ? mac : [mac]).filter(Boolean),
  other: (Array.isArray(other) ? other : [other]).filter(Boolean),
});
const both = (key: string) => keys(key, key);
const b = (id: string, group: Group, k: { mac: string[]; other: string[] }, web = true, label?: string): Binding => ({
  id,
  group,
  ...k,
  web,
  label,
});

export const BINDINGS: Binding[] = [
  b("newline", "editing", both("enter")),
  b("indent", "editing", both("tab")),
  b("outdent", "editing", both("shift-tab")),
  b("undo", "editing", primary("z")),
  b("redo", "editing", keys("cmd-shift-z", ["ctrl-shift-z", "ctrl-y"])),

  b("bold", "formatting", primary("b")),
  b("italic", "formatting", primary("i")),
  b("code", "formatting", primary("e")),
  b("math", "formatting", primary("m")),
  b("highlight", "formatting", primary("shift-y")),
  b("link", "formatting", primary("k"), false),
  b("kind-bullet", "formatting", keys("cmd-alt-0", "ctrl-shift-0"), false),
  b("kind-code", "formatting", keys("cmd-alt-8", "ctrl-shift-8"), false),

  b("complete", "outline", primary("enter")),
  b("collapse", "outline", primary("up")),
  b("expand", "outline", primary("down")),
  b("expand-all", "outline", both("ctrl-0"), false),
  b("level-1", "outline", both("ctrl-1"), false),
  b("level-4", "outline", both("ctrl-4"), false),
  b("move-up", "outline", primary("shift-up")),
  b("move-down", "outline", primary("shift-down")),
  b("move-to", "outline", primary("shift-m"), false),
  b("mirror", "outline", keys("cmd-alt-m", "alt-m"), false),
  b("link-to", "outline", primary("shift-k"), false),
  b("delete-bullet", "outline", primary("shift-backspace")),
  b("toggle-completed", "outline", primary("o")),
  b("content-width", "outline", keys("cmd-ctrl-w", "alt-w")),

  // ⌘⌥← / ⌘⌥→ switch tabs in Chrome and Firefox: the side buttons and ⌃⌘← / ⌃⌘→ instead.
  b("page-back", "navigation", keys(["mouse-back", "cmd-ctrl-left"], ["mouse-back", "alt-left"])),
  b("page-forward", "navigation", keys(["mouse-forward", "cmd-ctrl-right"], ["mouse-forward", "alt-right"])),
  b("zoom-in", "navigation", primary("]")),
  b("zoom-out", "navigation", primary("[")),
  b("home-page", "navigation", primary("shift-h")),
  b("scroll-top", "navigation", keys("cmd-alt-up", "ctrl-home")),
  b("scroll-bottom", "navigation", keys("cmd-alt-down", "ctrl-end")),
  b("jump", "navigation", primary("p")),
  b("star", "navigation", primary("shift-s")),
  b("today", "navigation", primary("shift-d")),
  // The browser's own: on a journal page, outside a bullet's text (where these select).
  b("previous-day", "navigation", primary("shift-left"), true, "web.keys.previous_day"),
  b("next-day", "navigation", primary("shift-right"), true, "web.keys.next_day"),
  b("calendar", "navigation", primary("shift-c")),

  b("find", "search", primary("f")),
  b("next-match", "search", primary("g"), false),
  b("prev-match", "search", primary("shift-g"), false),

  b("import", "app", primary("shift-i")),
  b("insert-image", "app", keys("cmd-alt-i", "alt-shift-i")),
  b("export-md", "app", primary("shift-e")),
  b("export-package", "app", keys("cmd-alt-e", "alt-shift-e")),
  // ⌘⇧⌫ / Ctrl+Shift+Delete clears browsing data.
  b("trash", "app", primary("shift-alt-t")),
  b("settings", "app", primary(",")),
];

/** Keys browsers keep for themselves: a page never sees them. */
const RESERVED = isMac
  ? ["cmd-n", "cmd-shift-n", "cmd-t", "cmd-shift-t", "cmd-w", "cmd-shift-w", "cmd-q", "cmd-alt-left", "cmd-alt-right", "ctrl-tab", "ctrl-shift-tab", "cmd-shift-delete"]
  : ["ctrl-n", "ctrl-shift-n", "ctrl-t", "ctrl-shift-t", "ctrl-w", "ctrl-shift-w", "ctrl-tab", "ctrl-shift-tab", "ctrl-pageup", "ctrl-pagedown", "alt-f4", "ctrl-shift-delete"];

const MODIFIERS = ["ctrl", "alt", "shift", "cmd"] as const;
type Modifier = (typeof MODIFIERS)[number];

/** `keys` with its modifiers in the desktop's order, so equal strokes are equal strings. */
export function normalize(keys: string): string {
  if (keys.startsWith("mouse-")) return keys;
  const parts = keys.endsWith("--") ? [...keys.slice(0, -2).split("-"), "-"] : keys.split("-");
  const key = parts.pop() ?? "";
  const mods = MODIFIERS.filter((m) => parts.includes(m));
  return [...mods, key].join("-");
}

/** A browser can't give this key to a page. */
export function reserved(keys: string): boolean {
  return RESERVED.includes(normalize(keys));
}

const STORAGE = "flowie.keys";

function loadOverrides(): Record<string, string[]> {
  try {
    const value = JSON.parse(localStorage.getItem(STORAGE) ?? "{}") as unknown;
    if (!value || typeof value !== "object") return {};
    const out: Record<string, string[]> = {};
    for (const [id, keys] of Object.entries(value)) {
      if (Array.isArray(keys) && keys.every((k) => typeof k === "string")) out[id] = keys.map(normalize);
    }
    return out;
  } catch {
    return {};
  }
}

/** Rebound keys, by id. */
export const overrides = signal<Record<string, string[]>>(loadOverrides());

function save(next: Record<string, string[]>): void {
  overrides.value = next;
  try {
    localStorage.setItem(STORAGE, JSON.stringify(next));
  } catch {
    // Storage blocked: the keys hold until the page closes.
  }
}

/** Give `id` the keys `keys` (an empty list unbinds it). */
export function setKeys(id: string, keys: string[]): void {
  save({ ...overrides.value, [id]: keys.map(normalize) });
}

/** Back to `id`'s default keys, or every id's when `id` is undefined. */
export function resetKeys(id?: string): void {
  if (id === undefined) return save({});
  const { [id]: _, ...rest } = overrides.value;
  save(rest);
}

export function binding(id: string): Binding | undefined {
  return BINDINGS.find((b) => b.id === id);
}

export function defaults(id: string): string[] {
  const found = binding(id);
  return (found ? (isMac ? found.mac : found.other) : []).map(normalize);
}

/** `id`'s keys now. */
export function keysFor(id: string): string[] {
  return overrides.value[id] ?? defaults(id);
}

/** Every id whose keys are `keys`, for conflicts. */
const byKeys = computed(() => {
  const map = new Map<string, string[]>();
  for (const { id } of BINDINGS) {
    for (const key of keysFor(id)) map.set(key, [...(map.get(key) ?? []), id]);
  }
  return map;
});

/** Other ids with `keys` too. */
export function conflicts(id: string, keys: string): string[] {
  return (byKeys.value.get(normalize(keys)) ?? []).filter((other) => other !== id);
}

const CODES: Record<string, string> = {
  ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
  Enter: "enter", NumpadEnter: "enter", Tab: "tab", Backspace: "backspace", Delete: "delete",
  Escape: "escape", Space: "space", Home: "home", End: "end", PageUp: "pageup", PageDown: "pagedown",
  BracketLeft: "[", BracketRight: "]", Comma: ",", Period: ".", Slash: "/", Backslash: "\\",
  Semicolon: ";", Quote: "'", Backquote: "`", Minus: "-", Equal: "=",
};

/** The key `event` is, by its place on the keyboard (Option changes the character on a Mac). */
function keyOf(event: KeyboardEvent): string | undefined {
  const code = event.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3).toLowerCase();
  if (/^(Digit|Numpad)[0-9]$/.test(code)) return code.slice(-1);
  if (/^F([1-9]|1[0-9])$/.test(code)) return code.toLowerCase();
  return CODES[code] ?? (event.key.length === 1 ? event.key.toLowerCase() : undefined);
}

/** The stroke `event` is, in the table's notation; undefined for a lone modifier. */
export function strokeOf(event: KeyboardEvent): string | undefined {
  const key = keyOf(event);
  if (!key) return undefined;
  const held: Record<Modifier, boolean> = { ctrl: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, cmd: event.metaKey };
  return [...MODIFIERS.filter((m) => held[m]), key].join("-");
}

/** The side button `event` is pressing, if it is one. */
export function mouseStrokeOf(event: MouseEvent): string | undefined {
  return event.button === 3 ? "mouse-back" : event.button === 4 ? "mouse-forward" : undefined;
}

/** Whether `event` is one of `id`'s keys. */
export function matches(id: string, event: KeyboardEvent | MouseEvent): boolean {
  const stroke = event instanceof KeyboardEvent ? strokeOf(event) : mouseStrokeOf(event);
  return !!stroke && keysFor(id).includes(stroke);
}

const SYMBOLS: Record<Modifier, string> = { ctrl: "⌃", alt: "⌥", shift: "⇧", cmd: "⌘" };
const WORDS: Record<Modifier, string> = { ctrl: "Ctrl", alt: "Alt", shift: "Shift", cmd: "Win" };

function keyName(key: string): string {
  switch (key) {
    case "up": return "↑";
    case "down": return "↓";
    case "left": return "←";
    case "right": return "→";
    case "enter": return "Enter";
    case "backspace": return "Backspace";
    case "delete": return isMac ? "⌦" : "Delete";
    case "tab": return "Tab";
    case "space": return "Space";
    case "escape": return "Esc";
    case "home": return "Home";
    case "end": return "End";
    case "pageup": return "PgUp";
    case "pagedown": return "PgDn";
    case "mouse-back": return t("settings.shortcuts.mouse_back");
    case "mouse-forward": return t("settings.shortcuts.mouse_forward");
    default: return key.toUpperCase();
  }
}

/** `keys` as the desktop writes them: "⌘⇧D" on macOS, "Ctrl+Shift+D" elsewhere. */
export function keyText(keys: string): string {
  if (keys.startsWith("mouse-")) return keyName(keys);
  const parts = normalize(keys).split("-");
  const key = keys.endsWith("--") ? "-" : parts.pop() ?? "";
  const mods = (parts as Modifier[]).map((m) => (isMac ? SYMBOLS[m] : WORDS[m]));
  return [...mods, keyName(key)].join(isMac ? "" : "+");
}

/** `id`'s first key as text, for hints; its label when it has none. */
export function hint(id: string): string {
  const first = keysFor(id).find((k) => !k.startsWith("mouse-")) ?? keysFor(id)[0];
  return first ? keyText(first) : label(id);
}

export function label(id: string): string {
  const found = binding(id);
  return t(found?.label ?? `shortcut.${id}`);
}

/** A modifier's name in prose ("⌥" on macOS, "Alt" elsewhere), for `{{mod:…}}`. */
export function modifierName(modifier: string): string {
  const m = modifier as Modifier;
  return isMac ? SYMBOLS[m] ?? "fn" : WORDS[m] ?? "Fn";
}
