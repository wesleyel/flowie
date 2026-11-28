// Putting the caret in a row's text.

/** Put the caret in row `id`'s text, at its end. */
export function focusRow(id: string): void {
  const text = document.querySelector<HTMLElement>(`.rows [data-id="${CSS.escape(id)}"] .text`);
  if (!text) return;
  text.focus();
  const range = document.createRange();
  range.selectNodeContents(text);
  range.collapse(false);
  const selection = getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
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
