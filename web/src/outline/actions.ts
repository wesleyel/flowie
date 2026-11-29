// What the rows' buttons and keys do: a call to the worker, then the page drawn again.
import { call } from "../core/rpc";
import type { Row } from "../core/protocol";
import { refresh, root, rows, search, textSaved } from "../state/page";
import { safeUrl, type Click } from "./markup/segments";

export async function toggleCollapsed(row: Row): Promise<void> {
  await call("setCollapsed", { id: row.id, collapsed: !row.collapsed });
  await refresh();
}

export async function toggleStarred(row: Row): Promise<void> {
  await call("setStarred", { id: row.id, starred: !row.starred });
  await refresh();
}

export async function setCompleted(row: Row, completed: boolean): Promise<void> {
  await call("setCompleted", { id: row.id, completed });
  await refresh();
}

export async function setKind(row: Row, kind: string): Promise<void> {
  await call("setKind", { id: row.id, kind });
  await refresh(row.id);
}

export async function remove(row: Row): Promise<void> {
  await call("delete", { id: row.id });
  await refresh();
}

/** Save row `id`'s typed text. */
export async function saveText(id: string, text: string): Promise<void> {
  await call("setText", { id, text });
  textSaved(id, text);
}

export function setEditing(id: string | undefined): Promise<void> {
  return call("setEditing", { id });
}

/** Enter: a new bullet after `row`, with the caret in it. */
export async function newAfter(row: Row): Promise<void> {
  const id = await call("createAfter", { sibling: row.id, text: "" });
  await refresh(id);
}

/** Tab and Shift-Tab. */
export async function indent(row: Row, outdent: boolean): Promise<void> {
  if (outdent) await call("outdent", { id: row.id, root: root.value });
  else await call("indent", { id: row.id });
  await refresh(row.id);
}

/** Backspace in an empty bullet: delete it, caret to the row above. */
export async function removeEmpty(row: Row, index: number): Promise<void> {
  const above = rows.value[index - 1]?.id;
  await call("delete", { id: row.id });
  await refresh(above);
}

/** A new top-level bullet at the end of the page (the form under the outline). */
export async function addAtEnd(text: string): Promise<void> {
  await call("create", { parent: root.value, index: rows.value.filter((row) => row.depth === 0).length, text });
  await refresh();
}

/** Move bullet up one position (⌘⌥↑). */
export async function moveUp(row: Row): Promise<void> {
  await call("moveUp", { id: row.id });
  await refresh(row.id);
}

/** Move bullet down one position (⌘⌥↓). */
export async function moveDown(row: Row): Promise<void> {
  await call("moveDown", { id: row.id });
  await refresh(row.id);
}

/** Drop bullet `id` at `place` (JSON from dropPlace). */
export async function dropBullet(id: string, place: string): Promise<void> {
  await call("dropBullet", { id, place });
  await refresh(id);
}

/** Follow what was clicked in a bullet's text: a web address opens in a new tab, a `flowie:`
 * link opens its bullet as the page, a tag, mention or date searches for it (shown in the top
 * bar's search field, as the desktop does). */
export function follow(click: Click): void {
  if (click.type === "url") {
    const url = safeUrl(click.url);
    if (url) open(url, "_blank", "noopener,noreferrer");
  } else if (click.type === "bullet") {
    location.hash = click.id;
  } else {
    const field = document.getElementById("search");
    if (field instanceof HTMLInputElement) {
      field.value = click.query;
      field.focus();
    }
    search(click.query);
  }
}
