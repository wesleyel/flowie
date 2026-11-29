// Settings → Sync: connect a self-hosted flowie-server, see sync status, resolve conflict
// copies, start over from the server, and download backups.
import { useEffect, useState } from "preact/hooks";
import { call } from "../../core/rpc";
import { loadSyncConfig, saveSyncConfig, syncTarget } from "../../core/sync";
import { storageKind } from "../../core/storage";
import type { Backup, LostCopy, SyncView } from "../../core/protocol";
import { on } from "../../core/rpc";
import { t } from "../../i18n";
import { refresh } from "../../state/page";
import { status, statusTitle } from "../../state/session";
import { Field, PageTitle, Section } from "../controls";
import type { SettingsTab } from "../tabs";

// ── Status badge ────────────────────────────────────────────────────────────

function statusLine(view: SyncView): string {
  if (view.phase === "off") return t("settings.sync.status.off");
  if (view.phase === "syncing") return t("settings.sync.status.syncing");
  if (view.phase === "synced") {
    const ago = Math.round((Date.now() - view.at) / 1000);
    if (ago < 60) return t("settings.sync.status.synced");
    const mins = Math.floor(ago / 60);
    return t("settings.sync.status.last_synced", { time: mins === 1 ? "1 min ago" : `${mins} mins ago` });
  }
  return t("settings.sync.status.offline");
}

// ── Conflict copies ──────────────────────────────────────────────────────────

function LostItem({ item, onDone }: { item: LostCopy; onDone: () => void }) {
  const [msg, setMsg] = useState("");
  const label = item.field === "note"
    ? t("settings.sync.lost.note_of", { bullet: item.bullet ?? t("settings.sync.lost.deleted") })
    : t("settings.sync.lost.text_of", { bullet: item.bullet ?? t("settings.sync.lost.deleted") });
  const restore = async () => {
    await call("restoreLost", { index: item.index });
    setMsg(t("settings.sync.lost.restored"));
    await refresh();
    onDone();
  };
  const dismiss = async () => {
    await call("dismissLost", { index: item.index });
    onDone();
  };
  return (
    <div class="lost-item">
      <div class="lost-label">{label}</div>
      <div class="lost-value">{item.value}</div>
      {msg
        ? <div class="lost-msg">{msg}</div>
        : <div class="lost-actions">
            <button type="button" onClick={() => void restore()}>{t("settings.sync.lost.restore")}</button>
            <button type="button" onClick={() => void dismiss()}>{t("settings.sync.lost.dismiss")}</button>
          </div>
      }
    </div>
  );
}

function LostSection() {
  const [items, setItems] = useState<LostCopy[] | null>(null);

  const load = async () => {
    const raw = await call("lost", {});
    // lost() returns a JSON string from wasm
    const parsed: LostCopy[] = typeof raw === "string" ? JSON.parse(raw) : raw;
    setItems(parsed);
  };

  useEffect(() => { void load(); }, []);

  if (!items || items.length === 0) return null;
  return (
    <Section>
      <Field label={t("settings.sync.lost.label")} hint={t("settings.sync.lost.hint")}>
        <div class="lost-list">
          {items.map((item) => (
            <LostItem key={item.index} item={item} onDone={() => void load()} />
          ))}
        </div>
      </Field>
    </Section>
  );
}

// ── Backups ───────────────────────────────────────────────────────────────────

function BackupList() {
  const [backups, setBackups] = useState<Backup[]>([]);

  useEffect(() => {
    void call("backups", {}).then(setBackups);
  }, []);

  if (backups.length === 0) return null;

  const download = async (name: string) => {
    const bytes = await call("exportBackup", { name });
    const blob = new Blob([bytes.buffer as ArrayBuffer], { type: "application/octet-stream" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <Section>
      <Field label={t("settings.sync.backup")} >
        <div class="backup-list">
          {backups.map((b) => {
            const date = new Date(b.at).toLocaleString();
            return (
              <div key={b.name} class="backup-item">
                <span class="backup-name">{b.name}</span>
                <span class="backup-date">{date}</span>
                <button type="button" onClick={() => void download(b.name)}>Download</button>
              </div>
            );
          })}
        </div>
      </Field>
    </Section>
  );
}

// ── Start over ────────────────────────────────────────────────────────────────

function StartOver({ onDone }: { onDone: () => void }) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState("");

  const doIt = async () => {
    setError("");
    try {
      await call("startOver", {});
      const config = loadSyncConfig();
      const target = syncTarget(config);
      await call("setSync", { sync: target });
      await refresh();
      setConfirming(false);
      onDone();
    } catch (e) {
      setError(t("settings.sync.start_over.failed", { error: String(e) }));
    }
  };

  if (!confirming) {
    return (
      <button type="button" class="danger" onClick={() => setConfirming(true)}>
        {t("settings.sync.start_over.button")}
      </button>
    );
  }
  return (
    <div class="start-over-confirm">
      <div class="confirm-text">{t("settings.sync.start_over.detail")}</div>
      {error && <div class="confirm-error">{error}</div>}
      <div class="confirm-actions">
        <button type="button" class="danger" onClick={() => void doIt()}>
          {t("settings.sync.start_over.confirm")}
        </button>
        <button type="button" onClick={() => setConfirming(false)}>
          {t("settings.sync.start_over.cancel")}
        </button>
      </div>
    </div>
  );
}

// ── Main tab ──────────────────────────────────────────────────────────────────

function Sync() {
  const config = loadSyncConfig();
  const [enabled, setEnabled] = useState(config.enabled);
  const [server, setServer] = useState(config.server);
  const [token, setToken] = useState(config.token);
  const [view, setView] = useState<SyncView>({ phase: enabled && config.server && config.token ? "syncing" : "off" });
  const [key, setKey] = useState(0); // remount lost/backup sections after startOver

  useEffect(() => {
    return on("sync", (event) => setView(event.view));
  }, []);

  const save = async (nextEnabled: boolean, nextServer: string, nextToken: string) => {
    const next = { enabled: nextEnabled, server: nextServer, token: nextToken };
    saveSyncConfig(next);
    const target = syncTarget(next);
    await call("setSync", { sync: target });
    const fallback = storageKind.value === "memory" ? t("web.general.storage.memory_short") : undefined;
    if (target) {
      status.value = "syncing…";
      statusTitle.value = fallback;
    } else {
      status.value = nextEnabled ? "not connected" : "local";
      statusTitle.value = fallback;
    }
  };

  const toggleEnabled = async (on: boolean) => {
    setEnabled(on);
    let nextServer = server;
    if (on && !nextServer.trim()) {
      try {
        const res = await fetch(new URL("/v1/health", location.origin));
        if (res.ok && (await res.text()).trim() === "ok") {
          nextServer = location.origin;
          setServer(nextServer);
        }
      } catch {
        // Static host: leave the server field empty for the user to fill in.
      }
    }
    await save(on, nextServer, token);
  };

  const apply = async () => {
    await save(enabled, server, token);
  };

  const target = syncTarget({ enabled, server, token });
  const statusText = statusLine(view);

  return (
    <>
      <PageTitle>{t("settings.sync.title")}</PageTitle>

      <Section>
        <Field label={t("settings.sync.status.off")}>
          <label class="toggle-row">
            <input
              type="checkbox"
              checked={enabled}
              onChange={(e) => void toggleEnabled(e.currentTarget.checked)}
            />
            {enabled ? t("settings.sync.mode.server") : t("settings.sync.mode.off")}
          </label>
        </Field>

        {enabled && (
          <>
            <div class="sync-status" data-phase={view.phase}>
              {statusText}
              {view.phase === "offline" && (
                <div class="sync-detail">{t("settings.sync.status.offline_detail", { error: view.error })}</div>
              )}
              {!target && (
                <div class="sync-detail">{t("settings.sync.status.incomplete_hint")}</div>
              )}
            </div>

            <Field label={t("settings.sync.server.label")} hint={t("settings.sync.server.hint")}>
              <input
                type="url"
                class="settings-input"
                value={server}
                placeholder="https://sync.example.com"
                onInput={(e) => setServer(e.currentTarget.value)}
                onBlur={() => void apply()}
              />
            </Field>

            <Field label={t("settings.sync.token.label")} hint={t("settings.sync.token.hint")}>
              <input
                type="password"
                class="settings-input"
                value={token}
                placeholder={t("settings.sync.token.placeholder")}
                onInput={(e) => setToken(e.currentTarget.value)}
                onBlur={() => void apply()}
              />
            </Field>
          </>
        )}
      </Section>

      {enabled && view.phase !== "off" && (
        <>
          <LostSection key={key} />
          <BackupList key={key} />
          <Section>
            <Field label={t("settings.sync.start_over.label")} hint={t("settings.sync.start_over.hint")}>
              <StartOver onDone={() => setKey((k) => k + 1)} />
            </Field>
          </Section>
        </>
      )}
    </>
  );
}

export const tab: SettingsTab = { id: "sync", title: "settings.tab.sync", order: 40, component: Sync };
