// What the page and the worker say to each other. A new call is a line in `Calls` and its
// handler in worker/index.ts (type-checked against flowie-wasm's bindings); the page then
// reaches it with `call` from core/rpc.ts.

/** One row of a page (flowie-wasm's `RowView`). */
export interface Row {
  id: string;
  depth: number;
  text: string;
  note: string;
  kind: string;
  completed: boolean;
  collapsed: boolean;
  has_children: boolean;
  starred: boolean;
  /** The image file an image row shows, or empty. */
  image: string;
  /** The image's size in pixels; 0 when not known (or not an image row). */
  width: number;
  height: number;
}

/** A page on the way down from Home, for breadcrumbs. */
export interface Crumb {
  id: string;
  text: string;
}

/** One run of a bullet's text (flowie-wasm's `markup`): `start..end` in UTF-16 code units
 * (JavaScript string indices), what it is, and its style. Marker runs (`**`, `[`, `](url)`…)
 * are hidden when the text is shown formatted. */
export interface MarkupRun {
  start: number;
  end: number;
  kind:
    | { type: "text" | "marker" | "code" | "tag" | "mention" | "date" }
    | { type: "math"; display: boolean }
    | { type: "link"; url: string; bullet: string | null };
  bold: boolean;
  italic: boolean;
  strike: boolean;
  highlight: boolean;
  /** Index into red, orange, yellow, green, blue, purple, gray, or null. */
  color: number | null;
}

/** The calls the worker answers, with their arguments and results. */
export interface Calls {
  /** Open the outline (sync off until `setSync`); `persistent` is false when this browser keeps
   * it in memory only. */
  start: { args: Record<string, never>; result: { persistent: boolean } };
  /** Turn sync on with a server, move it to another, or turn it off (null). */
  setSync: { args: { sync: SyncTarget | null }; result: void };
  /** Conflict copies, oldest first. */
  lost: { args: Record<string, never>; result: LostCopy[] };
  restoreLost: { args: { index: number }; result: void };
  dismissLost: { args: { index: number }; result: void };
  /** Replace this browser's outline with the server's (a copy of it kept as a backup). */
  startOver: { args: Record<string, never>; result: void };
  /** Copies of the outline kept in this browser, newest first. */
  backups: { args: Record<string, never>; result: Backup[] };
  /** A backup's database file. */
  exportBackup: { args: { name: string }; result: Uint8Array };
  removeBackup: { args: { name: string }; result: void };
  page: { args: { root?: string; query?: string }; result: Row[] };
  starred: { args: Record<string, never>; result: Crumb[] };
  setStarred: { args: { id: string; starred: boolean }; result: void };
  today: { args: Record<string, never>; result: string };
  path: { args: { id: string }; result: Crumb[] };
  create: { args: { parent?: string; index: number; text: string }; result: string };
  createAfter: { args: { sibling: string; text: string }; result: string };
  setText: { args: { id: string; text: string }; result: void };
  setKind: { args: { id: string; kind: string }; result: void };
  setCompleted: { args: { id: string; completed: boolean }; result: void };
  setCollapsed: { args: { id: string; collapsed: boolean }; result: void };
  indent: { args: { id: string }; result: boolean };
  outdent: { args: { id: string; root?: string }; result: boolean };
  delete: { args: { id: string }; result: void };
  setEditing: { args: { id?: string }; result: void };
  undo: { args: Record<string, never>; result: boolean };
  redo: { args: Record<string, never>; result: boolean };
  /** The markup runs of each text, in order. */
  markup: { args: { texts: string[] }; result: MarkupRun[][] };
  /** Toggle a format on a selection; returns updated text and new selection. */
  toggleFormat: { args: { text: string; start: number; end: number; format: string }; result: { text: string; start: number; end: number } };
  /** Bullets whose text matches `query`, excluding `exclude` ids. */
  quickFind: { args: { query: string; exclude: string[]; limit: number }; result: QuickFindItem[] };
  /** Move bullet up one step in its sibling order. JSON EditOutcome. */
  moveUp: { args: { id: string; root?: string }; result: string };
  /** Move bullet down one step in its sibling order. JSON EditOutcome. */
  moveDown: { args: { id: string; root?: string }; result: string };
  /** Compute a drop target from drag geometry; returns a JSON DropPlace. */
  dropPlace: { args: { root?: string; dragged?: string; above?: string; aboveDepth: number; belowDepth?: number; depth: number }; result: string };
  /** Drop bullet `id` at the previously computed `place` (JSON DropPlace). JSON EditOutcome. */
  dropBullet: { args: { id: string; place: string }; result: string };
  /** Backlinks to `id`'s page: links and mirrors pointing at it. */
  backlinks: { args: { id: string }; result: BacklinkItem[] };
  /** A single bullet's summary (text, path, etc.). */
  getBullet: { args: { id: string }; result: { id: string; text: string; completed: boolean; starred: boolean; has_children: boolean; path: Crumb[] } };
  /** A Markdown link to bullet `id` (e.g. `[Title](flowie:ID)`). */
  getLinkMarkdown: { args: { id: string; untitled: string }; result: string };
  /** Move bullet `id` to be a child of `parent` (undefined = Home). JSON EditOutcome. */
  moveTo: { args: { id: string; parent?: string }; result: string };
  /** The saved searches (desktop's saved search list), JSON string[]. */
  savedSearches: { args: Record<string, never>; result: string[] };
  /** Whether completed rows are hidden on this device. */
  hideCompleted: { args: Record<string, never>; result: boolean };
  /** Set whether completed rows are hidden. */
  setHideCompleted: { args: { hide: boolean }; result: void };
  /** Import Markdown, plain text or OPML at the end of page `parent` (Home when absent); the number of bullets added. */
  importText: { args: { content: string; parent?: string }; result: number };
  /** Page `root` (Home when absent) as Markdown, plain text or OPML. */
  exportText: { args: { format: "markdown" | "text" | "opml"; root?: string }; result: string };
  /** Page `root` (Home's bullets when absent) as a `.flowie` archive titled after the page. */
  exportPackage: { args: { root?: string }; result: Uint8Array };
  /** Open a `.flowie` archive for preview; throws when it isn't a valid package. */
  packagePreview: { args: { bytes: Uint8Array }; result: PackagePreview };
  /** Compare the previewed package with the outline again. */
  packageRefreshPreview: { args: Record<string, never>; result: PackageComparison };
  /** Import the previewed package at the end of page `parent`; the number of bullets added. Throws `outline_changed` (after refreshing the comparison) when the outline changed since. */
  packageImport: { args: { parent?: string }; result: number };
  /** Apply the previewed package's update, taking the package's version of conflicts `takeTheirs`. Throws `outline_changed` like `packageImport`. */
  packageApplyUpdate: { args: { takeTheirs: string[] }; result: void };
  /** Image file `name`: from this browser, else from the sync server (then kept here); null when neither has it. */
  image: { args: { name: string }; result: Uint8Array | null };
  /** Add images as bullets, one undo step: into bullet `at` when it is empty, else after it, else at the end of page `page`. `errors` are `unsupported` or `too_large`, one per file left out. */
  insertImages: { args: { files: Uint8Array[]; at?: string; page?: string }; result: { ids: string[]; errors: string[] } };
  /** Add the tutorial (`text`: its source with placeholders filled; `icon`: the picture's bytes). `seed`: a new outline's (top of Home, no undo step), else at the end of Home. Its top bullet. */
  insertTutorial: { args: { text: string; icon?: Uint8Array; seed: boolean }; result: string };
  /** What is in the Trash, newest first. Reading it permanently removes entries older than 30 days. */
  trashed: { args: Record<string, never>; result: TrashedItem[] };
  /** Restore bullet `id` from Trash. JSON EditOutcome. */
  restore: { args: { id: string }; result: string };
  /** Open the journal page for `date` (YYYY-MM-DD), creating it if missing. Returns its id. */
  openDay: { args: { date: string }; result: string };
  /** The journal page for `date` (YYYY-MM-DD), or null. */
  journalDay: { args: { date: string }; result: string | null };
  /** The date (YYYY-MM-DD) bullet `id` is the journal page of, or null. */
  journalDate: { args: { id: string }; result: string | null };
}

export interface TrashedItem {
  id: string;
  text: string;
  count: number;
  deleted_at: number;
}

/** One backlink from `backlinks`. */
export interface BacklinkItem {
  id: string;
  target: string;
  text: string;
  completed: boolean;
  mirror: boolean;
  path: Crumb[];
}

/** One result from `quickFind`. */
export interface QuickFindItem {
  id: string;
  text: string;
  plain: string;
  path: Crumb[];
}

export type Op = keyof Calls;

export interface Request<K extends Op = Op> {
  id: number;
  op: K;
  args: Calls[K]["args"];
}

/** What the worker says on its own: the outline changed from the server, sync's status did, or
 * the first edit since the page opened was made. */
export type WorkerEvent = { event: "changed" } | { event: "sync"; view: SyncView } | { event: "edited" };

export type Reply = { id: number; result: unknown } | { id: number; error: string } | WorkerEvent;

/** Where to sync: a server's address (no slash at the end) and this device's token. */
export interface SyncTarget {
  server: string;
  token: string;
}

/** Where sync stands, as the worker reports it (the desktop's `SyncPhase`). */
export type SyncView =
  | { phase: "off" }
  | { phase: "syncing" }
  /** Everything here is on the server and nothing newer waits there, as of `at` (ms). */
  | { phase: "synced"; at: number }
  /** The last call failed and is tried again: `network` when the server couldn't be reached,
   * `token` when it refused the token, else `status` is its answer. */
  | { phase: "offline"; error: string; reason: "network" | "token" | "server"; status?: number };

/** Text that lost to another device's edit at the same time (flowie-wasm's `lost`). */
export interface LostCopy {
  index: number;
  id: string;
  field: "text" | "note";
  value: string;
  /** The bullet's plain text, or null when it was deleted since. */
  bullet: string | null;
  at: number;
}

/** A copy of the outline kept in this browser: before the first sync with a server, or before
 * starting over from one. */
export interface Backup {
  name: string;
  kind: "before-sync" | "replaced";
  /** When it was taken (ms). */
  at: number;
}

/** How a previewed `.flowie` package compares with the outline. */
export interface PackageComparison {
  /** It was imported before. */
  already: boolean;
  /** What updating the earlier import would change, or null when there is nothing to update. */
  update: {
    changed: number;
    added: number;
    removed: number;
    deleted_here: number;
    /** Bullets changed both here and in the package, with each side's plain text. */
    conflicts: { id: string; mine: string; theirs: string }[];
  } | null;
}

/** A `.flowie` package opened for preview. */
export interface PackagePreview {
  title: string;
  author: string;
  count: number;
  images: number;
  /** Its first lines, plain text. */
  preview: { depth: number; text: string }[];
  comparison: PackageComparison;
}
