// Where the page is in starting up, and sync's status for the top bar.
import { signal } from "@preact/signals";

/** `ready` once the worker has opened the outline. */
export type Phase = "starting" | "ready";

export const phase = signal<Phase>("starting");
/** Sync's status line ("up to date", "syncing…", "local"), or an error. */
export const status = signal("starting…");
/** More about the status, shown on hover. */
export const statusTitle = signal<string | undefined>(undefined);
