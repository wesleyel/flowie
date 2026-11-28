// Drawing a bullet's formatted text into its element, and reading a click on it back as an
// offset in the source. Every drawn piece carries the source offset it starts at (`data-s`),
// and its one text node holds exactly that stretch of the source, so a point in it is
// `data-s` plus the offset in the node (both in UTF-16 code units).
import { renderMath } from "./math";
import { segments, sourceOffset, type Click, type Segment } from "./segments";
import type { MarkupRun } from "./runs";

const clicks = new WeakMap<Element, Click>();
const pieces = new WeakMap<Element, Segment>();

/** Replace `element`'s content with `text` formatted by `runs`. */
export function renderRich(element: HTMLElement, text: string, runs: MarkupRun[]): void {
  const fragment = document.createDocumentFragment();
  for (const segment of segments(text, runs)) {
    let node: HTMLElement;
    if (segment.type === "math") {
      node = document.createElement("span");
      node.className = segment.display ? "math display" : "math";
      node.contentEditable = "false";
      renderMath(node, segment.source, segment.display);
    } else {
      const click = segment.click;
      if (click && click.type !== "search") {
        const link = document.createElement("a");
        link.href = click.type === "bullet" ? `#${click.id}` : click.url;
        if (click.type === "url") link.title = click.url;
        node = link;
      } else {
        node = document.createElement("span");
      }
      if (segment.classes.length) node.className = segment.classes.join(" ");
      node.textContent = text.slice(segment.start, segment.end);
      if (click) clicks.set(node, click);
    }
    node.dataset.s = String(segment.start);
    pieces.set(node, segment);
    fragment.append(node);
  }
  element.replaceChildren(fragment);
}

/** What clicking `target` (inside a formatted text) does, if anything. */
export function clickAt(target: EventTarget | null): Click | undefined {
  let node = target instanceof Node ? target : null;
  for (; node; node = node.parentNode) {
    const click = node instanceof Element ? clicks.get(node) : undefined;
    if (click) return click;
  }
  return undefined;
}

function caretFromPoint(x: number, y: number): { node: Node; offset: number } | undefined {
  const doc = document as Document & { caretRangeFromPoint?: (x: number, y: number) => Range | null };
  if (doc.caretPositionFromPoint) {
    const position = doc.caretPositionFromPoint(x, y);
    return position ? { node: position.offsetNode, offset: position.offset } : undefined;
  }
  const range = doc.caretRangeFromPoint?.(x, y);
  return range ? { node: range.startContainer, offset: range.startOffset } : undefined;
}

/** The piece of `element` that `node` is in. */
function pieceOf(element: HTMLElement, node: Node | null): { piece: Element; segment: Segment } | undefined {
  for (; node && node !== element; node = node.parentNode) {
    const segment = node instanceof Element ? pieces.get(node) : undefined;
    if (segment) return { piece: node as Element, segment };
  }
  return undefined;
}

/** The source offset of the point `x, y` in `element`'s formatted text of `length` code units:
 * a formula's start or end, whichever half was clicked; past the text, its end. */
export function sourceAt(element: HTMLElement, x: number, y: number, length: number): number {
  const caret = caretFromPoint(x, y);
  if (!caret || !element.contains(caret.node)) return length;
  const found = pieceOf(element, caret.node);
  if (found?.segment.type === "math") {
    const box = found.piece.getBoundingClientRect();
    return sourceOffset(found.segment, x < box.left + box.width / 2 ? 0 : 1);
  }
  if (found && caret.node.nodeType === Node.TEXT_NODE) return sourceOffset(found.segment, caret.offset);
  // A point between pieces: the start of the piece after it, or the end of the text.
  const parent = caret.node === element ? element : found?.piece;
  const next = parent?.childNodes[caret.offset];
  const segment = next instanceof Element ? pieces.get(next) : undefined;
  if (segment) return segment.start;
  return found ? found.segment.end : length;
}
