// Recently Deleted: API reads purge anything older than Flowie's 30-day retention period.
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { TrashedItem } from "../core/protocol";
import { t } from "../i18n";
import { refresh } from "../state/page";

export function Trash({ onClose }: { onClose: () => void }) {
  const [items, setItems] = useState<TrashedItem[]>([]);
  useEffect(() => { void call("trashed", {}).then(setItems); }, []);

  const restore = async (id: string) => {
    await call("restore", { id });
    setItems((current) => current.filter((item) => item.id !== id));
    await refresh();
  };

  return (
    <dialog open class="page-dialog" aria-label={t("web.pages.trash.title")} onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section class="page-card">
        <button class="page-close" onClick={onClose} aria-label={t("web.ui.close")}>×</button>
        <h2 class="settings-title">{t("web.pages.trash.title")}</h2>
        <p class="page-hint">{t("web.pages.trash.retention")}</p>
        {items.length ? <ul class="trash-list">{items.map((item) => <li key={item.id}>
          <div><strong>{item.text || t("common.untitled")}</strong><small>{t("web.pages.trash.count", { count: item.count })} · {new Intl.DateTimeFormat(undefined, { dateStyle: "medium" }).format(item.deleted_at)}</small></div>
          <button onClick={() => void restore(item.id)}>{t("web.pages.trash.restore")}</button>
        </li>)}</ul> : <p>{t("web.pages.trash.empty")}</p>}
      </section>
    </dialog>
  );
}
