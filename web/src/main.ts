import { loadBootFonts, loadDeferredFonts } from "./fonts";
import { applyWebUpdate, registerServiceWorker } from "./pwa";

interface ImageEntry {
  name: string;
  bytes: Uint8Array;
}

interface StorageBridge {
  hasOpfs(): boolean;
  takeDb(): Uint8Array | null;
  takeImages(): ImageEntry[];
  saveDb(bytes: Uint8Array): boolean;
  flushOnLeave(): boolean;
  saveSnapshot(name: string, bytes: Uint8Array): void;
  saveImage(name: string, bytes: Uint8Array): void;
  clearImages(): void;
  flush(): Promise<void>;
}

declare global {
  var __flowieStorage: StorageBridge;
  var __flowieFlush: (() => Promise<void>) | undefined;
  var __flowieApplyWebUpdate: (() => Promise<void>) | undefined;
  var __flowieInspect: (() => string) | undefined;
}

function startStorageWorker(): Promise<StorageBridge> {
  return new Promise((resolve) => {
    const worker = new Worker(new URL("./storage-worker.ts", import.meta.url), { type: "module" });
    // ID 0 is the fire-and-forget leave barrier. Explicit flushes always await their own ID.
    let flushId = 1;
    let workerFailed = false;
    const pendingFlushes = new Map<number, () => void>();
    let readyResolved = false;

    const fallback = (): StorageBridge => ({
      hasOpfs: () => false,
      takeDb: () => null,
      takeImages: () => [],
      saveDb: () => false,
      flushOnLeave: () => false,
      saveSnapshot: () => {},
      saveImage: () => {},
      clearImages: () => {},
      flush: async () => {},
    });

    worker.onerror = () => {
      workerFailed = true;
      if (!readyResolved) {
        readyResolved = true;
        resolve(fallback());
      }
    };

    worker.onmessage = (event: MessageEvent) => {
      const msg = event.data;
      if (msg.type === "ready" && !readyResolved) {
        readyResolved = true;
        const hasOpfs = Boolean(msg.hasOpfs);
        let initialDb: Uint8Array | null = msg.db ?? null;
        let initialImages: ImageEntry[] = msg.images ?? [];

        resolve({
          hasOpfs: () => hasOpfs,
          takeDb: () => {
            const db = initialDb;
            initialDb = null;
            return db;
          },
          takeImages: () => {
            const imgs = initialImages;
            initialImages = [];
            return imgs;
          },
          saveDb: (bytes: Uint8Array) => {
            if (!hasOpfs) return false;
            const copy = new Uint8Array(bytes);
            worker.postMessage({ type: "saveDb", bytes: copy }, [copy.buffer]);
            return !workerFailed; // Queued, not a durability acknowledgement.
          },
          flushOnLeave: () => {
            if (!hasOpfs || workerFailed) return false;
            worker.postMessage({ type: "flush", id: 0 });
            return true;
          },
          saveSnapshot: (name: string, bytes: Uint8Array) => {
            if (!hasOpfs) return;
            const copy = new Uint8Array(bytes);
            worker.postMessage({ type: "saveSnapshot", name, bytes: copy }, [copy.buffer]);
          },
          saveImage: (name: string, bytes: Uint8Array) => {
            if (!hasOpfs) return;
            const copy = new Uint8Array(bytes);
            worker.postMessage({ type: "saveImage", name, bytes: copy }, [copy.buffer]);
          },
          clearImages: () => {
            if (!hasOpfs) return;
            worker.postMessage({ type: "clearImages" });
          },
          flush: () => {
            if (!hasOpfs) return Promise.resolve();
            const id = flushId++;
            return new Promise<void>((done) => {
              pendingFlushes.set(id, done);
              worker.postMessage({ type: "flush", id });
            });
          },
        });
      } else if (msg.type === "flushed") {
        const done = pendingFlushes.get(msg.id);
        if (done) {
          pendingFlushes.delete(msg.id);
          done();
        }
      }
    };

    worker.postMessage({ type: "init" });
  });
}

function createMemoryStorageBridge(): StorageBridge {
  return {
    hasOpfs: () => false,
    takeDb: () => null,
    takeImages: () => [],
    saveDb: () => false,
    flushOnLeave: () => false,
    saveSnapshot: () => {},
    saveImage: () => {},
    clearImages: () => {},
    flush: async () => {},
  };
}

function installSandboxLocalStorage(lang: string | null): void {
  const mem = new Map<string, string>();
  if (lang === "zh-CN" || lang === "en") {
    mem.set("flowie.config", JSON.stringify({ language: lang }));
  }
  const fakeStorage: Storage = {
    get length() {
      return mem.size;
    },
    clear() {
      mem.clear();
    },
    getItem(key: string) {
      return mem.has(key) ? mem.get(key)! : null;
    },
    key(index: number) {
      return Array.from(mem.keys())[index] ?? null;
    },
    removeItem(key: string) {
      mem.delete(key);
    },
    setItem(key: string, value: string) {
      mem.set(key, String(value));
    },
  };
  try {
    Object.defineProperty(window, "localStorage", {
      value: fakeStorage,
      configurable: true,
    });
  } catch {
    // Ignore if browser forbids redefining window.localStorage.
  }
}

function installEmulatedDprResizeGuard(): void {
  if (typeof ResizeObserverEntry === "undefined") return;
  const desc = Object.getOwnPropertyDescriptor(ResizeObserverEntry.prototype, "devicePixelContentBoxSize");
  if (!desc?.get) return;
  const getBox = desc.get;
  try {
    Object.defineProperty(ResizeObserverEntry.prototype, "devicePixelContentBoxSize", {
      ...desc,
      get(this: ResizeObserverEntry) {
        const sizes = getBox.call(this) as ReadonlyArray<ResizeObserverSize> | undefined;
        const first = sizes?.[0];
        const dpr = window.devicePixelRatio || 1;
        const rect = this.contentRect;
        if (
          !first ||
          Math.abs(first.inlineSize / dpr - rect.width) > 2 ||
          Math.abs(first.blockSize / dpr - rect.height) > 2
        ) {
          return [{ inlineSize: Math.round(rect.width * dpr), blockSize: Math.round(rect.height * dpr) }];
        }
        return sizes;
      },
    });
  } catch {
    // Ignore if the runtime freezes ResizeObserverEntry.prototype.
  }
}

async function boot(): Promise<void> {
  installEmulatedDprResizeGuard();
  const params = new URLSearchParams(window.location.search);
  const isSandbox = params.get("sandbox") === "1";
  if (isSandbox) {
    installSandboxLocalStorage(params.get("lang"));
  } else {
    registerServiceWorker();
  }
  const [storage, wasm, bootFonts] = await Promise.all([
    isSandbox ? Promise.resolve(createMemoryStorageBridge()) : startStorageWorker(),
    import("../pkg/flowie_app.js").then(async (m) => {
      await m.default();
      return m;
    }),
    loadBootFonts(),
  ]);
  globalThis.__flowieStorage = storage;
  globalThis.__flowieFlush = () => {
    // Saves wait for commits to pause; post the latest copy before waiting for the worker.
    wasm.flush_flowie_db?.();
    return storage.flush();
  };
  globalThis.__flowieApplyWebUpdate = applyWebUpdate;

  await wasm.start_flowie(bootFonts, loadDeferredFonts());
}

boot().catch((err) => {
  console.error("Flowie failed to start:", err);
  const zh = (new URLSearchParams(location.search).get("lang") || navigator.language).startsWith("zh");
  const message = err instanceof Error ? err.message : String(err);
  const details = [document.body.innerText.trim(), message].filter(Boolean).join("\n");
  const graphics = /webgpu|webgl|graphics backend|graphics adapter/i.test(details);
  const panel = document.createElement("main");
  panel.lang = zh ? "zh-CN" : "en";
  panel.style.cssText = "box-sizing:border-box;height:100%;overflow:auto;padding:8vh 6vw;font:16px/1.6 system-ui;color-scheme:light dark;background:Canvas;color:CanvasText";
  const title = document.createElement("h1");
  title.textContent = zh ? "Flowie 未能启动" : "Flowie couldn’t start";
  const help = document.createElement("p");
  help.textContent = graphics
    ? (zh ? "请检查浏览器是否开启了图形加速，重启浏览器后再试。" : "Check that graphics acceleration is enabled, then restart your browser.")
    : (zh ? "请检查网络连接和浏览器的网站存储权限后重试。" : "Check your connection and site storage permissions, then try again.");
  const retry = document.createElement("button");
  retry.textContent = zh ? "重新尝试" : "Try again";
  retry.style.cssText = "min-height:44px;padding:0 16px;margin:0 16px 16px 0;font:inherit;cursor:pointer";
  retry.onclick = () => location.reload();
  const download = document.createElement("a");
  download.href = "https://github.com/wesleyel/flowie/releases/latest";
  download.textContent = zh ? "下载桌面版" : "Download desktop app";
  const disclosure = document.createElement("details");
  const summary = document.createElement("summary");
  summary.textContent = zh ? "技术详情" : "Technical details";
  const pre = document.createElement("pre");
  pre.style.cssText = "white-space:pre-wrap;overflow-wrap:anywhere";
  pre.textContent = details;
  disclosure.append(summary, pre);
  panel.append(title, help, retry, download, disclosure);
  document.body.replaceChildren(panel);
  retry.focus();
});
