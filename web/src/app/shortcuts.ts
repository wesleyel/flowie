// The page's shortcuts: each key press (and mouse side button) runs the command its keys
// are bound to (app/keymap.ts, app/commands.ts). ⌘, and the content width work from the
// moment the page loads, connected or not; the rest once the outline is open. Settings'
// own fields keep the browser's undo, and the search field its own keys.
import { settingsTab } from "../settings/state";
import { COMMANDS, OUTSIDE_TEXT } from "./commands";
import { BINDINGS, matches } from "./keymap";

const ALWAYS = new Set(["settings", "content-width"]);

/** Whether a key press or click is a shortcut here, and which. */
function commandFor(event: KeyboardEvent | MouseEvent, ready: boolean): string | undefined {
  const target = event.target instanceof HTMLElement ? event.target : undefined;
  const inText = !!target?.isContentEditable;
  const inField = !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT");
  for (const { id } of BINDINGS) {
    if (!(id in COMMANDS) || !matches(id, event)) continue;
    if (!ALWAYS.has(id)) {
      if (!ready) continue;
      if ((id === "undo" || id === "redo") && (settingsTab.value || inField)) continue;
      if (inText && OUTSIDE_TEXT.has(id)) continue;
      if (inField && id !== "find" && id !== "jump" && id !== "settings") continue;
    }
    return id;
  }
  return undefined;
}

let ready = false;

addEventListener("keydown", (event) => {
  // Keys with no modifier belong to what has focus, except the side buttons below.
  if (!(event.metaKey || event.ctrlKey || event.altKey)) return;
  const id = commandFor(event, ready);
  if (!id) return;
  event.preventDefault();
  void COMMANDS[id]();
});

// Side buttons: the browser would go back or forward itself; the command does instead.
for (const type of ["mousedown", "auxclick"] as const) {
  addEventListener(type, (event) => {
    if (commandFor(event, ready)) event.preventDefault();
  });
}
addEventListener("mouseup", (event) => {
  const id = commandFor(event, ready);
  if (!id) return;
  event.preventDefault();
  void COMMANDS[id]();
});

/** From now on the outline is open: every shortcut works. */
export function installShortcuts(): void {
  ready = true;
}
