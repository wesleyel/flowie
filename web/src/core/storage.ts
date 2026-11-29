// How this browser keeps the outline: in persistent OPFS storage (`navigator.storage.persist()`),
// in best-effort OPFS storage (which a browser under storage pressure or Safari after seven days
// without opening an uninstalled site may clear), or in memory only (private windows).
import { signal } from "@preact/signals";

export type StorageKind = "persisted" | "opfs" | "memory";

export const storageKind = signal<StorageKind>("opfs");

export async function initStorage(opfs: boolean): Promise<void> {
  if (!opfs) {
    storageKind.value = "memory";
    return;
  }
  try {
    const granted = (await navigator.storage?.persisted?.()) || (await navigator.storage?.persist?.());
    storageKind.value = granted ? "persisted" : "opfs";
  } catch {
    storageKind.value = "opfs";
  }
}
