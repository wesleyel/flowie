// The outline and its sync run here, in a dedicated worker: OPFS gives SQLite synchronous file
// access only in one, so the outline is kept across reloads. The page sends calls and gets
// answers, and events when the outline changed from the server or sync's status did.
import init, { Outline, install_opfs, markup, toggle_format, opfs_files, opfs_remove, opfs_export, opfs_reserve } from "../../pkg/flowie_wasm.js";
import type { Calls, Op, Reply, Request, SyncTarget } from "../core/protocol";
import { Sync } from "./sync";
import { putImage, readImage } from "./images";

const scope = self as unknown as { postMessage(message: Reply): void; onmessage: ((event: MessageEvent<Request>) => void) | null };

let outline: Outline;
let sync: Sync | undefined;

/** Run an edit, push pending saves, and tell the page an edit happened. */
function edit<T>(f: () => T): T {
  const result = f();
  scope.postMessage({ event: "edited" });
  if (sync) void sync.push();
  return result;
}

async function snapshot(prefix: "before-sync" | "replaced"): Promise<void> {
  try {
    const count = opfs_files?.().length ?? 0;
    await opfs_reserve?.(Math.max(count + 2, 8));
    outline.snapshot(`flowie.sqlite.${prefix}-${Date.now()}`);
  } catch {
    // In-memory outline or snapshot slot already exists.
  }
}

async function setSyncTarget(target: SyncTarget | null): Promise<void> {
  sync?.stop();
  sync = undefined;
  if (!target) {
    outline.set_remote(null);
    scope.postMessage({ event: "sync", view: { phase: "off" } });
    return;
  }
  outline.set_remote(target.server);
  if (outline.cursor() == null && !outline.is_empty() && !outline.untouched_tutorial()) {
    await snapshot("before-sync");
  }
  sync = new Sync(outline, target, {
    onChange: () => scope.postMessage({ event: "changed" }),
    onStatus: (view) => scope.postMessage({ event: "sync", view }),
  });
  sync.start();
}

/** Store the previewed package's image files before it is imported. */
async function storePackageImages(): Promise<void> {
  for (const name of outline.package_image_names()) {
    const bytes = outline.package_image(name);
    if (bytes) await putImage(name, bytes);
  }
}

type Handlers = { [K in Op]: (args: Calls[K]["args"]) => Calls[K]["result"] | Promise<Calls[K]["result"]> };

const handlers: Handlers = {
  async start(_args) {
    await init();
    let persistent = true;
    try {
      await install_opfs();
    } catch (error) {
      // No OPFS (old browser or private window): keep the outline in memory.
      persistent = false;
      console.warn("Flowie: OPFS unavailable, keeping the outline in memory:", error);
    }
    outline = new Outline("flowie.sqlite", null);
    return { persistent };
  },

  async setSync({ sync: target }) {
    await setSyncTarget(target);
  },

  lost: () => JSON.parse(outline.lost()),

  restoreLost: ({ index }) => {
    outline.restore_lost(index);
    if (sync) void sync.push();
  },

  dismissLost: ({ index }) => {
    outline.dismiss_lost(index);
  },

  async startOver() {
    sync?.stop();
    sync = undefined;
    await snapshot("replaced");
    outline.free();
    try {
      opfs_remove?.("flowie.sqlite");
    } catch {
      // In-memory outline: nothing to delete.
    }
    outline = new Outline("flowie.sqlite", null);
  },

  backups: () => {
    try {
      const names: string[] = opfs_files?.() ?? [];
      return names
        .filter((name) => name !== "flowie.sqlite" && name.startsWith("flowie.sqlite."))
        .map((name) => {
          const kind = name.includes("before-sync") ? ("before-sync" as const) : ("replaced" as const);
          const tsMatch = /(\d{10,})/.exec(name);
          const at = tsMatch ? Number(tsMatch[1]) : 0;
          return { name, kind, at };
        });
    } catch {
      return [];
    }
  },

  exportBackup: ({ name }) => {
    const bytes = opfs_export?.(name) ?? new Uint8Array();
    return bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes as unknown as ArrayBufferLike);
  },

  removeBackup: ({ name }) => {
    opfs_remove?.(name);
  },

  page: ({ root, query }) => JSON.parse(outline.page(root, query)),
  importText: ({ content, parent }) => edit(() => outline.import_text(content, parent)),
  exportText: ({ format, root }) => outline.export_text(format, root),
  async exportPackage({ root }) {
    for (const name of outline.export_image_names(root)) {
      const bytes = await readImage(name);
      if (bytes) outline.stage_export_image(name, bytes);
    }
    return outline.export_package(root);
  },
  packagePreview: ({ bytes }) => JSON.parse(outline.package_preview(bytes)),
  packageRefreshPreview: () => JSON.parse(outline.package_refresh_preview()),
  async packageImport({ parent }) {
    await storePackageImages();
    return edit(() => outline.package_import(parent));
  },
  async packageApplyUpdate({ takeTheirs }) {
    await storePackageImages();
    edit(() => outline.package_apply_update(takeTheirs));
  },
  async image({ name }) {
    const here = await readImage(name);
    if (here) return here;
    const fetched = await sync?.fetchImage(name);
    if (!fetched || !outline.keep_image(name, fetched)) return null;
    await putImage(name, fetched);
    return fetched;
  },
  async insertTutorial({ text, icon, seed }) {
    let name: string | undefined;
    if (icon) {
      try {
        name = outline.stage_image(icon);
        await putImage(name, icon);
      } catch {
        name = undefined;
      }
    }
    return seed ? outline.insert_tutorial(text, name, true) : edit(() => outline.insert_tutorial(text, name, false));
  },
  async insertImages({ files, at, page }) {
    const errors: string[] = [];
    for (const bytes of files) {
      try {
        await putImage(outline.stage_image(bytes), bytes);
      } catch (error) {
        errors.push(error instanceof Error ? error.message : String(error));
      }
    }
    const { ids } = JSON.parse(edit(() => outline.insert_images(at, page))) as { ids: string[] };
    return { ids, errors };
  },
  starred: () => JSON.parse(outline.starred()),
  setStarred: ({ id, starred }) => edit(() => outline.set_starred(id, starred)),
  today: () => edit(() => outline.today()),
  path: ({ id }) => JSON.parse(outline.path(id)),
  create: ({ parent, index, text }) => edit(() => outline.create(parent, index, text)),
  createAfter: ({ sibling, text }) => edit(() => outline.create_after(sibling, text)),
  setText: ({ id, text }) => edit(() => outline.set_text(id, text)),
  setKind: ({ id, kind }) => {
    edit(() => outline.set_kind(id, kind));
  },
  setCompleted: ({ id, completed }) => edit(() => outline.set_completed(id, completed)),
  setCollapsed: ({ id, collapsed }) => edit(() => outline.set_collapsed(id, collapsed)),
  indent: ({ id }) => edit(() => outline.indent(id)),
  outdent: ({ id, root }) => edit(() => outline.outdent(id, root)),
  delete: ({ id }) => edit(() => outline.delete(id)),
  setEditing: ({ id }) => outline.set_editing(id),
  undo: () => edit(() => outline.undo()),
  redo: () => edit(() => outline.redo()),
  markup: ({ texts }) => JSON.parse(`[${texts.map((text) => markup(text)).join(",")}]`),
  toggleFormat: ({ text, start, end, format }) => JSON.parse(toggle_format(text, start, end, format)),
  quickFind: ({ query, exclude, limit }) => JSON.parse(outline.quick_find(query, exclude, limit)),
  trashed: () => JSON.parse(outline.trashed()),
  restore: ({ id }) => edit(() => outline.restore(id)),
  openDay: ({ date }) => edit(() => outline.open_day(date)),
  journalDay: ({ date }) => outline.journal_day(date) ?? null,
  journalDate: ({ id }) => outline.journal_date(id) ?? null,
  savedSearches: () => JSON.parse(outline.saved_searches()),
  hideCompleted: () => outline.hide_completed(),
  setHideCompleted: ({ hide }) => outline.set_hide_completed(hide),
  backlinks: ({ id }) => JSON.parse(outline.backlinks(id)),
  getBullet: ({ id }) => JSON.parse(outline.bullet(id)),
  getLinkMarkdown: ({ id, untitled }) => outline.link(id, untitled),
  moveTo: ({ id, parent }) => edit(() => outline.move_to(id, parent)),
  moveUp: ({ id, root }) => edit(() => outline.move_up(id, root)),
  moveDown: ({ id, root }) => edit(() => outline.move_down(id, root)),
  dropPlace: ({ root, dragged, above, aboveDepth, belowDepth, depth }) =>
    outline.drop_place(root, dragged, above, aboveDepth, belowDepth, depth),
  dropBullet: ({ id, place }) => edit(() => outline.drop_bullet(id, place)),
};

scope.onmessage = async ({ data: { id, op, args } }) => {
  try {
    const handler = handlers[op] as (args: unknown) => unknown;
    scope.postMessage({ id, result: await handler(args) });
  } catch (error) {
    scope.postMessage({ id, error: error instanceof Error ? error.message : String(error) });
  }
};
