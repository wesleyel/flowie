// ⌘P / Ctrl+P jump-to-page picker: quick-find across all pages, navigate on select.
import { useEffect, useRef, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { QuickFindItem } from "../core/protocol";
import { t } from "../i18n";

interface Props {
  onDone: () => void;
}

export function JumpTo({ onDone }: Props) {
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<QuickFindItem[]>([]);
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => { inputRef.current?.focus(); }, []);

  useEffect(() => {
    void call("quickFind", { query: query || " ", exclude: [], limit: 10 }).then((r) => {
      setItems(r);
      setActive(0);
    });
  }, [query]);

  const go = (item: QuickFindItem | undefined) => {
    if (!item) return;
    location.hash = item.id;
    onDone();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") { event.preventDefault(); setActive((a) => Math.min(a + 1, items.length - 1)); }
    else if (event.key === "ArrowUp") { event.preventDefault(); setActive((a) => Math.max(a - 1, 0)); }
    else if (event.key === "Enter") { event.preventDefault(); go(items[active]); }
    else if (event.key === "Escape") { event.preventDefault(); onDone(); }
  };

  return (
    <div class="jump-to" role="dialog" aria-label={t("common.search")}>
      <input
        ref={inputRef}
        type="search"
        class="jump-to-input"
        placeholder={t("common.search")}
        value={query}
        onInput={(e) => setQuery(e.currentTarget.value)}
        onKeyDown={onKeyDown}
      />
      <ul class="jump-to-list" role="listbox">
        {items.map((item, i) => (
          <li
            key={item.id}
            role="option"
            aria-selected={i === active}
            class={i === active ? "jump-to-item active" : "jump-to-item"}
            onMouseDown={(e) => { e.preventDefault(); go(item); }}
          >
            <span class="jump-to-text">{item.plain || item.text}</span>
            {item.path.length > 0 && (
              <span class="jump-to-path">{item.path.map((c) => c.text).join(" › ")}</span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
