// The page's commands, by keymap id (app/keymap.ts): what a shortcut, the command menu
// (chrome/CommandMenu.tsx) or a button runs. A bullet's own keys (Enter, Tab, ⌘↑ …) are
// the row's (outline/RowText.tsx); they are listed in the keymap but not here.
import { cycleContentWidth } from "../appearance";
import { call } from "../core/rpc";
import { chooseFiles } from "../pages/Files";
import { imageFiles, insertImages } from "../outline/images";
import { openSettings } from "../settings/state";
import { crumbs, openToday, refresh, root, rows, shiftJournalDay, starred } from "../state/page";

const fire = (name: string, detail?: unknown) => window.dispatchEvent(new CustomEvent(name, { detail }));

/** The bullet whose text has the caret, if one does. */
export function editingRow(): string | undefined {
  const active = document.activeElement;
  return active instanceof HTMLElement && active.isContentEditable ? (active.closest("li[data-id]") as HTMLElement | null)?.dataset.id : undefined;
}

/** Undo or redo; typing in a bullet is saved first (leaving it saves), so it is undone too. */
async function history(redo: boolean): Promise<void> {
  const active = document.activeElement;
  if (active instanceof HTMLElement && active.isContentEditable) active.blur();
  if (await call(redo ? "redo" : "undo", {})) await refresh();
}

export const COMMANDS: Record<string, () => unknown> = {
  undo: () => history(false),
  redo: () => history(true),
  settings: () => openSettings(),
  "content-width": () => cycleContentWidth(),
  "toggle-completed": () => fire("flowie:hide-completed"),
  "page-back": () => window.history.back(),
  "page-forward": () => window.history.forward(),
  "zoom-in": () => {
    const id = editingRow() ?? rows.value[0]?.id;
    if (id && id !== root.value) location.hash = id;
  },
  "zoom-out": () => {
    if (!root.value) return;
    const parent = crumbs.value.at(-2)?.id;
    location.hash = parent ?? "";
  },
  "home-page": () => (location.hash = ""),
  "scroll-top": () => window.scrollTo({ top: 0 }),
  "scroll-bottom": () => window.scrollTo({ top: document.documentElement.scrollHeight }),
  jump: () => fire("flowie:jump"),
  star: async () => {
    const id = root.value;
    if (!id) return;
    await call("setStarred", { id, starred: !starred.value.some((page) => page.id === id) });
    await refresh();
  },
  today: () => openToday(),
  "previous-day": () => shiftJournalDay(-1),
  "next-day": () => shiftJournalDay(1),
  calendar: () => fire("flowie:calendar"),
  find: () => {
    const field = document.getElementById("search") as HTMLInputElement | null;
    field?.focus();
    field?.select();
  },
  // The picker opens right away, while the key press or click still counts as the user's.
  import: () => chooseFiles((files) => fire("flowie:files", files)),
  "insert-image": () => {
    const at = editingRow();
    chooseFiles((files) => void insertImages(imageFiles(files), at), "image/png,image/jpeg,image/gif,image/webp");
  },
  "export-md": () => fire("flowie:files"),
  "export-package": () => fire("flowie:files"),
  trash: () => fire("flowie:trash"),
};

/** Commands that leave a bullet's text alone only outside it (inside, the keys edit text). */
export const OUTSIDE_TEXT = new Set(["previous-day", "next-day", "zoom-in", "scroll-top", "scroll-bottom"]);
