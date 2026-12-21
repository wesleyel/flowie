import { openStorage, withWorkspace } from "./storage.js";

const zh = navigator.language?.toLowerCase().startsWith("zh");
const tr = (english, chinese) => zh ? chinese : english;
const byId = id => document.getElementById(id);
const loading = tr("Opening workspace…", "正在打开工作区…");
document.documentElement.lang = zh ? "zh-CN" : "en";
byId("status").textContent = loading;
byId("reload").textContent = tr("Reload", "重新加载");
byId("reload").onclick = () => location.reload();
byId("retry").textContent = tr("Retry", "重试");
byId("download").textContent = tr("Download backup", "下载备份");

function failed(error) {
  console.error("Flowie", error);
  byId("status").textContent = String(error?.message || error);
  byId("reload").hidden = false;
  byId("startup").hidden = false;
}

function saveStatus(error) {
  byId("warning").hidden = !error;
  if (!error) return;
  console.error("Flowie storage", error);
  byId("message").textContent = tr(
    "Changes haven’t been saved. Keep this tab open and retry, or download a backup.",
    "更改尚未保存。请保持此标签页打开，重试或下载备份。",
  );
}

async function start() {
  byId("status").textContent = loading;
  const wasm = await import("./flowie.js");
  const store = await openStorage(wasm.flowieSnapshot, saveStatus);
  globalThis.__flowieRune = store;
  byId("retry").onclick = store.retry;
  byId("download").onclick = () => {
    try {
      const link = document.createElement("a");
      const blob = new Blob([wasm.flowieSnapshot()], { type: "application/vnd.sqlite3" });
      link.href = URL.createObjectURL(blob);
      link.download = "flowie-rune-" + Date.now() + ".sqlite";
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 60000);
    } catch (error) {
      byId("message").textContent = tr(
        "Backup failed. Keep this tab open and copy your notes before leaving.",
        "备份失败。请保持此标签页打开，离开前先复制笔记。",
      );
      console.error("Flowie backup", error);
    }
  };
  // Calling init runs the Rust #[wasm_bindgen(start)] entrypoint exactly once.
  await wasm.default({ module_or_path: new URL("./flowie_bg.wasm", import.meta.url) });
  store.install();
  byId("startup").hidden = true;
}

window.addEventListener("runepanic", () => failed(tr(
  "Flowie stopped unexpectedly. Reload to reopen the workspace.",
  "Flowie 意外停止。请重新加载以打开工作区。",
)));

if (!navigator.locks || !globalThis.indexedDB) {
  failed(tr(
    "Open Flowie on HTTPS or localhost in a browser with Web Locks and IndexedDB.",
    "请使用支持 Web Locks 和 IndexedDB 的浏览器，通过 HTTPS 或 localhost 打开 Flowie。",
  ));
} else {
  withWorkspace(() => {
    byId("status").textContent = tr(
      "The workspace is open in another tab. Close that tab to continue here.",
      "工作区已在另一个标签页打开。关闭该标签页后，这里将自动继续。",
    );
  }, start).catch(failed);
}
