// Adding images: pasted, dropped or picked files become image bullets (the text is the
// caption), as on the desktop. The worker keeps the files (worker/images.ts) and sync puts
// them on the server before the bullets.
import { toast } from "../chrome/Toast";
import { call } from "../core/rpc";
import { t } from "../i18n";
import { refresh, root } from "../state/page";

/** The image files among `files`. */
export function imageFiles(files: FileList | File[] | undefined | null): File[] {
  return Array.from(files ?? []).filter((file) => file.type.startsWith("image/"));
}

/** Add `files` as image bullets: into bullet `at` when it is empty, else after it, else at
 * the end of the open page; the caret goes to the last one's caption. */
export async function insertImages(files: File[], at?: string): Promise<void> {
  if (!files.length) return;
  const bytes = await Promise.all(files.map(async (file) => new Uint8Array(await file.arrayBuffer())));
  const { ids, errors } = await call("insertImages", { files: bytes, at, page: root.value });
  if (errors.length) toast(t(`image.${errors[0] === "too_large" ? "too_large" : "unsupported"}`));
  await refresh(ids[ids.length - 1]);
}
