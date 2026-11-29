// Starting up: open the outline in the worker (OPFS, local-first), then apply the sync
// config from localStorage if sync is on. The page works without a sync server; settings
// let you connect one later.
import { call, on } from "../core/rpc";
import { initStorage } from "../core/storage";
import { loadSyncConfig, syncTarget } from "../core/sync";
import { t } from "../i18n";
import { refresh } from "../state/page";
import { phase, status, statusTitle } from "../state/session";
import { installShortcuts } from "./shortcuts";
import { insertTutorial, seedTutorial } from "./tutorial";

export async function start(): Promise<void> {
  let memoryOnly = false;
  const fallbackTitle = () => (memoryOnly ? t("web.general.storage.memory_short") : undefined);

  on("sync", ({ view }) => {
    if (view.phase === "off") {
      status.value = "sync off";
      statusTitle.value = fallbackTitle();
    } else if (view.phase === "syncing") {
      status.value = "syncing…";
      statusTitle.value = fallbackTitle();
    } else if (view.phase === "synced") {
      status.value = "up to date";
      statusTitle.value = fallbackTitle();
    } else {
      status.value = "can't sync";
      statusTitle.value = view.error;
    }
  });

  // What sync brought: the row being typed in keeps its text (the worker holds what came for
  // it until typing ends, and RowText leaves an edited row's text alone), the rest redraw.
  on("changed", () => void refresh());

  const { persistent } = await call("start", {});
  memoryOnly = !persistent;
  void initStorage(persistent);
  statusTitle.value = fallbackTitle();

  // A new outline starts with the tutorial (before sync, so a first sync can leave it out).
  await seedTutorial();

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
  addEventListener("flowie:tutorial", () => {
    void insertTutorial(false).then((id) => {
      location.hash = id;
    });
  });
  installShortcuts();
  await refresh();
}
