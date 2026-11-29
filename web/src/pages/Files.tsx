// Import & Export (⌘⇧I / ⌘⇧E, Ctrl+Shift elsewhere): Markdown, plain text, OPML (Workflowy's
// export too) and `.flowie` packages in, the open page out. Files come from the picker or are
// dropped on the dialog and land at the end of the open page. A package opens a preview first:
// Import (a copy with new IDs when it was imported before) or Update, as on the desktop.
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { PackagePreview } from "../core/protocol";
import { t } from "../i18n";
import { crumbs, refresh, root } from "../state/page";

const ACCEPT = ".md,.markdown,.txt,.text,.opml,.xml,.flowie,text/*";

/** Open the file picker; `onPick` gets what was chosen. Call it from a click or key handler:
 * browsers open pickers only in answer to one. */
export function chooseFiles(onPick: (files: File[]) => void, accept = ACCEPT): void {
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  input.accept = accept;
  input.onchange = () => onPick(Array.from(input.files ?? []));
  input.click();
}

function download(name: string, data: string | Uint8Array, type: string): void {
  const part: BlobPart = typeof data === "string" ? data : (data.slice().buffer as ArrayBuffer);
  const url = URL.createObjectURL(new Blob([part], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  // Safari starts the download after the click returns.
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** The open page's name for a file name, without characters file systems refuse. */
function fileName(): string {
  const page = root.value ? crumbs.value.at(-1)?.text : undefined;
  return (page ?? "").replace(/[\\/:*?"<>|\n\r\t]+/g, " ").trim().slice(0, 80) || "Flowie";
}

function message(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  const known = ["not_a_package", "newer", "too_large", "damaged", "outline_changed"];
  return known.includes(text) ? t(`package.import.${text}`) : text;
}

const FORMATS = {
  markdown: { extension: "md", type: "text/markdown;charset=utf-8" },
  text: { extension: "txt", type: "text/plain;charset=utf-8" },
  opml: { extension: "opml", type: "text/x-opml;charset=utf-8" },
} as const;

export function Files({ onClose, initial }: { onClose: () => void; initial?: File[] }) {
  const [preview, setPreview] = useState<PackagePreview | null>(null);
  const [status, setStatus] = useState("");
  const [takeTheirs, setTakeTheirs] = useState<string[]>([]);

  const importFiles = async (files: File[]) => {
    for (const file of files) {
      try {
        if (file.name.toLowerCase().endsWith(".flowie")) {
          setPreview(await call("packagePreview", { bytes: new Uint8Array(await file.arrayBuffer()) }));
          setTakeTheirs([]);
          setStatus("");
          // One package preview at a time: the rest wait for the next pick.
          return;
        }
        const count = await call("importText", { content: await file.text(), parent: root.value });
        setStatus(t("web.files.imported", { count, name: file.name }));
        await refresh();
      } catch (error) {
        setStatus(message(error));
      }
    }
  };

  useEffect(() => {
    if (initial?.length) void importFiles(initial);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, []);

  const exportText = async (format: keyof typeof FORMATS) => {
    try {
      const text = await call("exportText", { format, root: root.value });
      download(`${fileName()}.${FORMATS[format].extension}`, text, FORMATS[format].type);
    } catch (error) {
      setStatus(message(error));
    }
  };

  const exportPackage = async () => {
    try {
      const bytes = await call("exportPackage", { root: root.value });
      download(`${fileName()}.flowie`, bytes, "application/zip");
    } catch (error) {
      setStatus(message(error));
    }
  };

  /** Run a package action; when the outline changed meanwhile, show the refreshed comparison. */
  const confirm = async (action: () => Promise<string>) => {
    try {
      setStatus(await action());
      setPreview(null);
      await refresh();
    } catch (error) {
      setStatus(message(error));
      if (preview) setPreview({ ...preview, comparison: await call("packageRefreshPreview", {}) });
      setTakeTheirs([]);
    }
  };

  const importPackage = () =>
    confirm(async () => t("web.files.imported_package", { count: await call("packageImport", { parent: root.value }) }));
  const updatePackage = () =>
    confirm(async () => {
      await call("packageApplyUpdate", { takeTheirs });
      return t("web.files.updated");
    });

  const update = preview?.comparison.update;
  return (
    <dialog
      open
      class="page-dialog"
      aria-label={t("web.files.title")}
      onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}
      onDragOver={(event) => event.preventDefault()}
      onDrop={(event) => { event.preventDefault(); void importFiles(Array.from(event.dataTransfer?.files ?? [])); }}
    >
      <section class="page-card file-card">
        <button class="page-close" onClick={onClose} aria-label={t("web.ui.close")}>×</button>
        {!preview ? <>
          <h2 class="settings-title">{t("web.files.title")}</h2>
          <h3 class="file-heading">{t("web.files.import_heading")}</h3>
          <div class="file-actions">
            <button onClick={() => chooseFiles((files) => void importFiles(files))}>{t("web.files.import")}</button>
          </div>
          <p class="page-hint">{t("web.files.drop_hint")}</p>
          <h3 class="file-heading">{t("web.files.export_heading", { page: root.value ? fileName() : t("web.files.home") })}</h3>
          <div class="file-actions">
            <button onClick={() => void exportText("markdown")}>Markdown</button>
            <button onClick={() => void exportText("text")}>{t("web.files.plain_text")}</button>
            <button onClick={() => void exportText("opml")}>OPML</button>
            <button onClick={() => void exportPackage()}>{t("web.files.package")}</button>
          </div>
        </> : <>
          <h2 class="settings-title">{t("package.import.heading")}</h2>
          <h3 class="file-heading">{preview.title || t("common.untitled")}</h3>
          <p class="page-hint">{t("web.files.package_summary", { author: preview.author || "?", count: preview.count, images: preview.images })}</p>
          <ul class="package-preview">
            {preview.preview.map((item, index) => <li key={index} style={{ "--depth": Math.min(item.depth, 4) }}>{item.text || t("common.untitled")}</li>)}
            {preview.count > preview.preview.length && <li class="page-hint">{t("package.import.more", { count: preview.count - preview.preview.length })}</li>}
          </ul>
          {update ? <p class="page-hint">{t("package.update.summary", { changed: update.changed, added: update.added, removed: update.removed, conflicts: update.conflicts.length })}</p>
            : preview.comparison.already && <p class="page-hint">{t("package.update.nothing")}</p>}
          {update && update.conflicts.length > 0 && <div class="package-conflicts">
            <h3 class="file-heading">{t("package.update.conflicts_heading")}</h3>
            {update.conflicts.map((conflict) => <label class="package-conflict" key={conflict.id}>
              <span><small>{t("package.update.mine")}</small>{conflict.mine || t("common.untitled")}</span>
              <span><small>{t("package.update.theirs")}</small>{conflict.theirs || t("common.untitled")}</span>
              <span class="package-take">
                <input
                  type="checkbox"
                  checked={takeTheirs.includes(conflict.id)}
                  onChange={(event) => setTakeTheirs(event.currentTarget.checked ? [...takeTheirs, conflict.id] : takeTheirs.filter((id) => id !== conflict.id))}
                />
                {t("package.update.take_theirs")}
              </span>
            </label>)}
          </div>}
          <div class="file-actions">
            <button onClick={() => setPreview(null)}>{t("package.export.cancel")}</button>
            <button onClick={() => void importPackage()}>{t(preview.comparison.already ? "package.import.import_copy" : "package.import.import")}</button>
            {update && <button class="primary" onClick={() => void updatePackage()}>{t("package.update.update")}</button>}
          </div>
        </>}
        {status && <p class="file-status" role="status">{status}</p>}
      </section>
    </dialog>
  );
}
