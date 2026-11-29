// Image files in the browser: kept in the origin private file system (OPFS), in a folder of
// their own beside SQLite's, by their content's name (`<sha256>.<ext>`, as on the desktop).
// Without OPFS (a private window) they are kept in memory until the page closes.

interface SyncHandle {
  truncate(size: number): void;
  write(buffer: Uint8Array, options: { at: number }): number;
  flush(): void;
  close(): void;
}

const memory = new Map<string, Uint8Array>();
let folder: Promise<FileSystemDirectoryHandle | null> | undefined;

function images(): Promise<FileSystemDirectoryHandle | null> {
  folder ??= navigator.storage
    .getDirectory()
    .then((root) => root.getDirectoryHandle("images", { create: true }))
    .catch(() => null);
  return folder;
}

/** Store image file `name` (once: the same name is the same bytes). */
export async function putImage(name: string, bytes: Uint8Array): Promise<void> {
  const dir = await images();
  if (!dir) {
    memory.set(name, bytes);
    return;
  }
  if (await readImage(name)) return;
  // A sync access handle: workers have it in every browser with OPFS, `createWritable` not.
  const file = (await dir.getFileHandle(name, { create: true })) as FileSystemFileHandle & { createSyncAccessHandle(): Promise<SyncHandle> };
  const handle = await file.createSyncAccessHandle();
  try {
    handle.truncate(0);
    handle.write(bytes, { at: 0 });
    handle.flush();
  } finally {
    handle.close();
  }
}

/** Image file `name`, or null when this browser doesn't have it. */
export async function readImage(name: string): Promise<Uint8Array | null> {
  const dir = await images();
  if (!dir) return memory.get(name) ?? null;
  try {
    const file = await (await dir.getFileHandle(name)).getFile();
    return file.size ? new Uint8Array(await file.arrayBuffer()) : null;
  } catch {
    return null;
  }
}
