// Sync as Settings → Sync sets it up (the desktop's `SyncConfig`, without iCloud), kept in this
// browser: off, or a self-hosted server's address and this device's token. Before sync was a
// setting, the page kept only a token (`flowie.token`) and synced with the server it came from;
// such a browser starts with sync on with that server, so it goes on syncing the same outline.
import type { SyncTarget } from "./protocol";

export interface SyncConfig {
  enabled: boolean;
  /** The server's address, as typed. */
  server: string;
  /** This device's token, from `flowie-server token add`. */
  token: string;
}

const KEY = "flowie.sync";
const OLD_TOKEN = "flowie.token";

export function loadSyncConfig(): SyncConfig {
  const off: SyncConfig = { enabled: false, server: "", token: "" };
  try {
    const saved = localStorage.getItem(KEY);
    if (saved) return { ...off, ...(JSON.parse(saved) as Partial<SyncConfig>) };
    const token = localStorage.getItem(OLD_TOKEN);
    if (token) {
      const upgraded = { enabled: true, server: location.origin, token };
      saveSyncConfig(upgraded);
      localStorage.removeItem(OLD_TOKEN);
      return upgraded;
    }
  } catch {
    // Storage refused (some private windows) or garbled: sync stays off.
  }
  return off;
}

export function saveSyncConfig(config: SyncConfig): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(config));
  } catch {
    // A private window may refuse: the setting lasts until the page closes.
  }
}

/** A server's address as sync uses it: trimmed, `https://` when no scheme is given, no slash at
 * the end. It also names the backend sync keeps its place under, so another address starts
 * afresh (the page's own origin, as before sync was a setting). */
export function serverAddress(server: string): string {
  let address = server.trim().replace(/\/+$/, "");
  if (address && !/^[a-z][a-z0-9+.-]*:\/\//i.test(address)) address = `https://${address}`;
  return address;
}

/** Where to sync, when sync is on and has both an address and a token. */
export function syncTarget(config: SyncConfig): SyncTarget | null {
  const server = serverAddress(config.server);
  const token = config.token.trim();
  return config.enabled && server && token ? { server, token } : null;
}
