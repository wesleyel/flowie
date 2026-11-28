// Tag/mention (#/@ prefix) completion: appears while typing a # or @ run, queries
// `quick_find` as the user types, dismisses on Escape or click elsewhere.
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { QuickFindItem } from "../core/protocol";

interface Props {
  /** The word being typed, including its # or @ prefix. */
  query: string;
  /** The row's id, excluded from results. */
  excludeId: string;
  /** Called with the chosen label to insert (e.g. "#milk"). */
  onSelect: (text: string) => void;
  onDismiss?: () => void;
}

export function Completion({ query, excludeId, onSelect }: Props) {
  const [items, setItems] = useState<QuickFindItem[]>([]);

  useEffect(() => {
    if (query.length < 2) { setItems([]); return; }
    void call("quickFind", { query, exclude: [excludeId], limit: 8 }).then(setItems);
  }, [query, excludeId]);

  if (items.length === 0) return null;

  return (
    <div class="completion" role="listbox" aria-label="Completions">
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="option"
          class="completion-item"
          onMouseDown={(e) => {
            e.preventDefault();
            onSelect(item.plain || item.text);
          }}
        >
          <span class="completion-text">{item.plain || item.text}</span>
          {item.path.length > 0 && (
            <span class="completion-path">{item.path.map((c) => c.text).join(" › ")}</span>
          )}
        </button>
      ))}
    </div>
  );
}

/** Extract the current #/@ word being typed at `offset` in `text`, or undefined. */
export function completionQuery(text: string, offset: number): string | undefined {
  const before = text.slice(0, offset);
  const match = /(^|\s)([#@]\S*)$/.exec(before);
  if (!match) return undefined;
  const word = match[2];
  return word.length >= 1 ? word : undefined;
}
