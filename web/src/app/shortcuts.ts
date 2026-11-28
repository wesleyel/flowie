// Keys for the whole page, as on the desktop (app/keymap.rs). ⌘, (Ctrl+, elsewhere) opens
// Settings and ⌃⌘W (Alt+W elsewhere, the desktop's choice off the Mac: browsers keep Ctrl+W)
// steps through the content widths; both work from the moment the page loads, connected or not.
// Undo and redo for the outline come with it (installShortcuts): typing in a bullet is saved
// first (leaving it saves), so it is part of what undo takes back.
import { cycleContentWidth } from "../appearance";
import { call } from "../core/rpc";
import { chooseFiles } from "../pages/Files";
import { openSettings, settingsTab } from "../settings/state";
import { openToday, refresh, shiftJournalDay } from "../state/page";

export const isMac = /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);

type Shortcut = "settings" | "content-width";

/** How a shortcut is written on this platform, for hints. */
export function shortcutLabel(id: Shortcut): string {
  switch (id) {
    case "settings":
      return isMac ? "⌘," : "Ctrl+,";
    case "content-width":
      return isMac ? "⌃⌘W" : "Alt+W";
  }
}

function matches(id: Shortcut, event: KeyboardEvent): boolean {
  const { metaKey: meta, ctrlKey: ctrl, altKey: alt, shiftKey: shift } = event;
  switch (id) {
    case "settings":
      return event.key === "," && !alt && !shift && (isMac ? meta && !ctrl : ctrl && !meta);
    case "content-width": {
      // Option and AltGr change the key's character, so look at the key itself too.
      const w = event.code === "KeyW" || event.key.toLowerCase() === "w";
      return w && !shift && (isMac ? meta && ctrl && !alt : alt && !ctrl && !meta);
    }
  }
}

addEventListener("keydown", (event) => {
  if (matches("settings", event)) {
    event.preventDefault();
    openSettings();
  } else if (matches("content-width", event)) {
    event.preventDefault();
    cycleContentWidth();
  }
});

export function installShortcuts(): void {
  addEventListener("keydown", async (event) => {
    if (!(event.metaKey || event.ctrlKey) || (event.target instanceof HTMLElement && event.target.id === "search")) return;
    const key = event.key.toLowerCase();
    if (event.shiftKey && !event.altKey && key === "d") {
      event.preventDefault();
      await openToday();
      return;
    }
    if (event.shiftKey && !event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
      event.preventDefault();
      await shiftJournalDay(event.key === "ArrowLeft" ? -1 : 1);
      return;
    }
    if (event.shiftKey && !event.altKey && key === "c") {
      event.preventDefault();
      window.dispatchEvent(new CustomEvent("flowie:calendar"));
      return;
    }
    if (event.shiftKey && !event.altKey && key === "i") {
      // The picker opens right away, while the key press still counts as the user's.
      event.preventDefault();
      chooseFiles((files) => window.dispatchEvent(new CustomEvent("flowie:files", { detail: files })));
      return;
    }
    if (event.shiftKey && !event.altKey && key === "e") {
      event.preventDefault();
      window.dispatchEvent(new CustomEvent("flowie:files"));
      return;
    }
    if (event.shiftKey && event.altKey && key === "t") {
      event.preventDefault();
      window.dispatchEvent(new CustomEvent("flowie:trash"));
      return;
    }
    // Settings' own fields keep the browser's undo.
    if (settingsTab.value) return;
    const redo = (key === "z" && event.shiftKey) || (key === "y" && event.ctrlKey);
    if (key !== "z" && !redo) return;
    event.preventDefault();
    const active = document.activeElement;
    if (active instanceof HTMLElement && active.isContentEditable) active.blur();
    if (await call(redo ? "redo" : "undo", {})) await refresh();
  });
}
