// Only the tab holding this origin's exclusive workspace lock may instantiate
// SQLite. A waiting tab reads the database AFTER the previous owner leaves.
const NAME = "flowie-rune";
const STORE = "snapshots";
const RECOVERY = NAME + ":recovery:v1";

function connect() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(NAME, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("IndexedDB upgrade blocked"));
    request.onsuccess = () => resolve(request.result);
  });
}

// Resolve only after the transaction commits, not when an individual request
// succeeds. Overlapping readwrite transactions on the same store run in order.
function transaction(db, save, key = "current") {
  return new Promise((resolve, reject) => {
    const tx = save
      ? db.transaction(STORE, "readwrite", { durability: "strict" })
      : db.transaction(STORE);
    const store = tx.objectStore(STORE);
    const request = save ? store.put(save, key) : store.get(key);
    tx.onabort = () => reject(tx.error || new Error("IndexedDB transaction aborted"));
    tx.oncomplete = () => resolve(request.result);
  });
}

// Keep the v1 database and its "current" record unchanged. Image names are
// content hashes, never browser paths or URLs.
function imageKey(name) {
  if (typeof name !== "string" || !/^[0-9a-f]{64}\.(png|jpg|gif|webp|svg)$/.test(name)) {
    throw new Error("Invalid Flowie image name");
  }
  return "image:" + name;
}

function imageBytes(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length === 0 || bytes.length > 50 * 1024 * 1024) {
    throw new Error("Invalid Flowie image record");
  }
  return bytes;
}

// All puts run synchronously in the same task. The host never needs a
// second copy of the whole package.
function imageBatch(db) {
  const tx = db.transaction(STORE, "readwrite", { durability: "strict" });
  const store = tx.objectStore(STORE);
  let failure;
  const completion = new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(failure || tx.error || new Error("Image transaction aborted"));
  });
  return {
    put(name, bytes) {
      if (failure) return;
      try {
        // Structured clone also copies a view's entire backing buffer. Only
        // give IndexedDB this attachment, never the surrounding Wasm memory.
        const view = imageBytes(bytes);
        store.put(view.byteLength === view.buffer.byteLength ? view : view.slice(), imageKey(name));
      } catch (error) {
        failure = error;
        tx.abort();
      }
    },
    done() { return completion; },
  };
}

function encode(bytes) {
  // Multiple of three, so only the final chunk can have base64 padding.
  const size = 24576;
  let base64 = "";
  for (let i = 0; i < bytes.length; i += size) {
    base64 += btoa(String.fromCharCode(...bytes.subarray(i, i + size)));
  }
  return base64;
}

function checked(image) {
  if (!Number.isSafeInteger(image?.revision) || image.revision < 1 ||
      !(image.bytes instanceof Uint8Array) || !image.bytes.length) {
    throw new Error("Invalid Flowie database record");
  }
  return image;
}

function restore(saved) {
  const current = saved === undefined ? null : checked(saved);
  const raw = localStorage.getItem(RECOVERY);
  if (raw === null) return current;
  const copy = JSON.parse(raw);
  if (!Number.isSafeInteger(copy?.revision) || copy.revision < 1) {
    throw new Error("Invalid Flowie recovery record");
  }
  // A pagehide write can finish after the synchronous recovery copy was made.
  if (current && current.revision >= copy.revision) return current;
  const bytes = Uint8Array.from(atob(copy.base64), ch => ch.charCodeAt(0));
  return checked({ revision: copy.revision, bytes });
}

export async function openStorage(snapshot, notify) {
  const db = await connect();
  let original = restore(await transaction(db));
  let revision = original?.revision ?? 0;
  let dirtySince = null;
  let timer;
  let pending;
  let writing;
  let staged = 0;

  function changed() {
    const now = performance.now();
    dirtySince ??= now;
    clearTimeout(timer);
    // One SQLite export per burst of typing, with a bound for continuous edits.
    timer = setTimeout(save, Math.min(200, Math.max(0, dirtySince + 1500 - now)));
    window.addEventListener("beforeunload", beforeUnload);
  }

  function save() {
    clearTimeout(timer);
    if (dirtySince !== null) {
      try {
        pending = checked({ revision: ++revision, bytes: snapshot() });
        dirtySince = null;
      } catch (error) {
        notify(error);
        return;
      }
    }
    if (!pending || pending === writing) return;
    const image = pending;
    writing = image;
    transaction(db, image).then(() => {
      if (image !== pending) return;
      pending = writing = undefined;
      // A newer in-flight transaction must not lose its recovery copy.
      try { localStorage.removeItem(RECOVERY); } catch { /* Stale revision is ignored on load. */ }
      if (dirtySince === null) {
        window.removeEventListener("beforeunload", beforeUnload);
        notify(null);
      }
    }, error => {
      if (image !== pending) return;
      writing = undefined;
      notify(error);
    });
  }

  // IDB completion is asynchronous and a tab may close mid-write. Stage only
  // outstanding data, clearing this copy once the corresponding commit lands.
  function leave() {
    save();
    if (dirtySince !== null) return false;
    if (!pending || staged === pending.revision) return true;
    try {
      const copy = { revision: pending.revision, base64: encode(pending.bytes) };
      localStorage.setItem(RECOVERY, JSON.stringify(copy));
      staged = pending.revision;
      return true;
    } catch (error) {
      notify(error);
      return false;
    }
  }

  function beforeUnload(event) {
    if (!leave()) {
      event.preventDefault();
      event.returnValue = true;
    }
  }

  return {
    async readImage(name) {
      const bytes = await transaction(db, undefined, imageKey(name));
      return bytes === undefined ? undefined : imageBytes(bytes);
    },
    imageBatch() { return imageBatch(db); },
    takeDatabase() {
      if (original === undefined) throw new Error("Flowie is already open");
      const bytes = original?.bytes ?? null;
      original = undefined;
      return bytes;
    },
    changed,
    persist() {
      if (document.hidden) save();
    },
    install() {
      // Register after Rune's lifecycle callbacks so final editor commits land first.
      document.addEventListener("visibilitychange", () => { if (document.hidden) leave(); });
      window.addEventListener("pagehide", leave);
    },
    retry: save,
  };
}

export async function withWorkspace(waiting, start) {
  const timer = setTimeout(waiting, 300);
  try {
    await navigator.locks.request(NAME + ":writer", async () => {
      clearTimeout(timer);
      await start();
      // Keep ownership for the lifetime of this editing context. The browser
      // releases it on navigation/termination, including a renderer crash.
      await new Promise(() => {});
    });
  } finally {
    clearTimeout(timer);
  }
}
