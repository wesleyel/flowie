// The floating format bar: appears on a non-empty text selection, disappears on blur/collapse.
// ⌘B/I/E/M/Shift-Y are mirrored here as buttons.
import { call } from "../core/rpc";
import { getOffsets, placeCaret } from "./caret";
import { loadRuns } from "./markup/runs";

interface FormatButton {
  format: string;
  label: string;
  icon: string;
  key: string;
}

const BUTTONS: FormatButton[] = [
  { format: "bold",      label: "Bold",          icon: "B", key: "b" },
  { format: "italic",    label: "Italic",        icon: "I", key: "i" },
  { format: "strike",    label: "Strikethrough", icon: "S", key: "" },
  { format: "code",      label: "Inline code",   icon: "</>", key: "e" },
  { format: "highlight", label: "Highlight",     icon: "H", key: "" },
];

interface Props {
  element: HTMLElement;
  /** Called after a format is applied with the new text. */
  onFormatted: (text: string) => void;
}

export function FormatBar({ element, onFormatted }: Props) {
  const apply = async (format: string) => {
    const offsets = getOffsets(element);
    const text = element.textContent ?? "";
    const start = offsets?.start ?? 0;
    const end = offsets?.end ?? text.length;
    const result = await call("toggleFormat", { text, start, end, format });
    element.textContent = result.text;
    await loadRuns([result.text]);
    onFormatted(result.text);
    // Restore selection at the updated offsets.
    placeCaret(element, result.start);
    if (result.start !== result.end) {
      const sel = getSelection();
      if (sel && sel.rangeCount) {
        const range = sel.getRangeAt(0);
        range.collapse(false);
        // Extend selection to end.
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        let pos = 0;
        for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
          if (pos + n.length >= result.end) {
            range.setEnd(n, result.end - pos);
            break;
          }
          pos += n.length;
        }
        sel.removeAllRanges();
        sel.addRange(range);
      }
    }
  };

  return (
    <div class="format-bar" role="toolbar" aria-label="Format">
      {BUTTONS.map((btn) => (
        <button
          key={btn.format}
          type="button"
          title={btn.label + (btn.key ? ` (⌘${btn.key.toUpperCase()})` : "")}
          aria-label={btn.label}
          onMouseDown={(e) => {
            e.preventDefault();
            void apply(btn.format);
          }}
        >
          {btn.icon}
        </button>
      ))}
    </div>
  );
}

/** Install ⌘B/I/E/M/Shift-Y format shortcuts on a contenteditable `element`. */
export function handleFormatKey(event: KeyboardEvent, element: HTMLElement, onFormatted: (text: string) => void): boolean {
  if (!(event.metaKey || event.ctrlKey)) return false;
  const key = event.key.toLowerCase();
  const formats: Record<string, string> = { b: "bold", i: "italic", e: "code", m: "math" };
  const format = event.shiftKey && key === "y" ? "highlight" : formats[key];
  if (!format) return false;
  event.preventDefault();
  const offsets = getOffsets(element);
  const text = element.textContent ?? "";
  void call("toggleFormat", {
    text,
    start: offsets?.start ?? 0,
    end: offsets?.end ?? text.length,
    format,
  }).then((result) => {
    element.textContent = result.text;
    void loadRuns([result.text]).then(() => onFormatted(result.text));
    placeCaret(element, result.end);
  });
  return true;
}
