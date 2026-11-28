// "Move to…" picker: a quick-find field that lets the user pick a page to move a bullet
// under. Appears as a small popover; Enter or click moves the bullet.
import { useEffect, useRef, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { QuickFindItem } from "../core/protocol";
import { refresh } from "../state/page";
import { t } from "../i18n";

interface Props {
  id: string;
  onDone: () => void;
}

export function MoveTo({ id, onDone }: Props) {
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<QuickFindItem[]>([]);
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => { inputRef.current?.focus(); }, []);

  useEffect(() => {
    if (!query) { setItems([]); return; }
    void call("quickFind", { query, exclude: [id], limit: 8 }).then((r) => {
      setItems(r);
      setActive(0);
    });
  }, [query, id]);

  const moveTo = async (parent: string | undefined) => {
    await call("moveTo", { id, parent });
    await refresh(id);
    onDone();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") { event.preventDefault(); setActive((a) => Math.min(a + 1, items.length - 1)); }
    else if (event.key === "ArrowUp") { event.preventDefault(); setActive((a) => Math.max(a - 1, 0)); }
    else if (event.key === "Enter") { event.preventDefault(); void moveTo(items[active]?.id); }
    else if (event.key === "Escape") { event.preventDefault(); onDone(); }
  };

  return (
    <div class="move-to" role="dialog" aria-label={t("slash.move")}>
      <input
        ref={inputRef}
        type="search"
        class="move-to-input"
        placeholder={t("common.search")}
        value={query}
        onInput={(e) => setQuery(e.currentTarget.value)}
        onKeyDown={onKeyDown}
      />
      {items.length > 0 && (
        <ul class="move-to-list" role="listbox">
          {items.map((item, i) => (
            <li
              key={item.id}
              role="option"
              aria-selected={i === active}
              class={i === active ? "move-to-item active" : "move-to-item"}
              onMouseDown={(e) => { e.preventDefault(); void moveTo(item.id); }}
            >
              <span class="move-to-text">{item.plain || item.text}</span>
              {item.path.length > 0 && (
                <span class="move-to-path">{item.path.map((c) => c.text).join(" › ")}</span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
