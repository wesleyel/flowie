// Backlinks panel: shown under the outline when zoomed into a bullet, lists bullets that
// link to or mirror this page, links first then mirrors.
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { BacklinkItem } from "../core/protocol";
import { t } from "../i18n";

interface Props {
  id: string;
}

export function Backlinks({ id }: Props) {
  const [items, setItems] = useState<BacklinkItem[] | null>(null);

  useEffect(() => {
    setItems(null);
    void call("backlinks", { id }).then(setItems);
  }, [id]);

  if (items === null) return null;
  if (items.length === 0) return null;

  return (
    <section class="backlinks" aria-label={t("web.ui.backlinks")}>
      <h2 class="backlinks-heading">{t("web.ui.backlinks")}</h2>
      <ul class="backlinks-list">
        {items.map((item) => (
          <li key={item.id} class={item.completed ? "backlink done" : "backlink"}>
            <a href={`#${item.id}`} class={item.mirror ? "backlink-mirror" : "backlink-link"}>
              {item.text || t("web.ui.untitled")}
            </a>
            {item.path.length > 0 && (
              <span class="backlink-path">
                {item.path.map((c, i) => (
                  <span key={c.id}>
                    {i > 0 && " › "}
                    <a href={`#${c.id}`}>{c.text || t("web.ui.untitled")}</a>
                  </span>
                ))}
              </span>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
