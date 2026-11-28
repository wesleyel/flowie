// Starting up: open the outline in the worker (OPFS, local-first), then apply the sync
// config from localStorage if sync is on. The page works without a sync server; settings
// let you connect one later.
import { call, on } from "../core/rpc";
import { loadSyncConfig, syncTarget } from "../core/sync";
import { isEditing } from "../state/editing";
import { refresh } from "../state/page";
import { phase, status, statusTitle } from "../state/session";
import { installShortcuts } from "./shortcuts";

export async function start(): Promise<void> {
  on("sync", ({ view }) => {
    if (view.phase === "off") {
      status.value = "sync off";
      statusTitle.value = undefined;
    } else if (view.phase === "syncing") {
      status.value = "syncing…";
      statusTitle.value = undefined;
    } else if (view.phase === "synced") {
      status.value = "up to date";
      statusTitle.value = undefined;
    } else {
      status.value = "can't sync";
      statusTitle.value = view.error;
    }
  });

  // Don't redraw while someone is typing.
  on("changed", () => {
    if (!isEditing()) void refresh();
  });

  const { persistent } = await call("start", {});
  if (!persistent) statusTitle.value = "This browser can't keep the outline: it is fetched again from the server each time.";

  // Apply sync config: turn it on if the user had it configured.
  const config = loadSyncConfig();
  const target = syncTarget(config);
  if (target) {
    status.value = "syncing…";
    await call("setSync", { sync: target });
  } else {
    status.value = "local";
  }

  phase.value = "ready";
  addEventListener("hashchange", () => void refresh());
  installShortcuts();
  await refresh();
}
