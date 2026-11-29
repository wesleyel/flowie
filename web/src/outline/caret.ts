// Putting the caret in a row's text.

/** Where typing goes between a key that moves the caret to another row (Enter, an arrow…)
 * and that row's drawing, which waits on the worker: typed there, it would land in the row
 * being left. `focusRow` types it into the row the caret goes to. */
let held: HTMLTextAreaElement | undefined;
/** Keys pressed meanwhile that aren't text (Tab, Enter, an arrow, a shortcut): pressed again
 * in the row, in order, after the text. */
let keys: KeyboardEventInit[] = [];

/** Keep what is typed from now until the next `focusRow`. */
export function holdTyping(): void {
  if (!held) {
    held = document.createElement("textarea");
    held.setAttribute("aria-hidden", "true");
    held.tabIndex = -1;
    held.style.cssText = "position:fixed;top:0;left:-9999px;width:1px;height:1px;opacity:0";
    held.addEventListener("keydown", (event) => {
      const text = event.key.length === 1 && !event.metaKey && !event.ctrlKey;
      if (text || event.key === "Backspace" || event.isComposing || ["Shift", "Control", "Alt", "Meta"].includes(event.key)) return;
      event.preventDefault();
      event.stopPropagation();
      const { key, code, shiftKey, metaKey, ctrlKey, altKey } = event;
      keys.push({ key, code, shiftKey, metaKey, ctrlKey, altKey, bubbles: true, cancelable: true });
    });
    document.body.append(held);
  }
  held.value = "";
  keys = [];
  held.focus({ preventScroll: true });
}

/** Put the caret in row `id`'s text, at its end, and type there what was held meanwhile. */
export function focusRow(id: string): void {
  const text = document.querySelector<HTMLElement>(`.rows [data-id="${CSS.escape(id)}"] .text`);
  if (!text) return;
  const holding = !!held && document.activeElement === held;
  const typed = holding ? held!.value : "";
  const pressed = holding ? keys : [];
  keys = [];
  text.focus();
  const range = document.createRange();
  range.selectNodeContents(text);
  range.collapse(false);
  const selection = getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
  // As typing: the row's input handling and the browser's undo see it.
  if (typed) document.execCommand("insertText", false, typed);
  for (const init of pressed) text.dispatchEvent(new KeyboardEvent("keydown", init));
}

/** The UTF-16 caret offsets of the current selection inside `element`, or undefined when
 * the caret is not in it. */
export function getOffsets(element: HTMLElement): { start: number; end: number } | undefined {
  const selection = getSelection();
  if (!selection || selection.rangeCount === 0) return undefined;
  const range = selection.getRangeAt(0);
  if (!element.contains(range.commonAncestorContainer)) return undefined;
  const measure = (node: Node, offset: number): number => {
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    let pos = 0;
    for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
      if (n === node) return pos + offset;
      pos += n.length;
    }
    return pos;
  };
  const start = measure(range.startContainer, range.startOffset);
  const end = range.collapsed ? start : measure(range.endContainer, range.endOffset);
  return { start, end };
}

/** Put the caret `offset` UTF-16 code units into `element`'s text (its end, past it). */
export function placeCaret(element: HTMLElement, offset: number): void {
  const range = document.createRange();
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  let left = offset;
  let placed = false;
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    if (left <= node.length) {
      range.setStart(node, left);
      placed = true;
      break;
    }
    left -= node.length;
  }
  if (!placed) range.selectNodeContents(element);
  range.collapse(placed);
  const selection = getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}
