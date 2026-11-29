// The page's rows, keyed by bullet, and the form that adds a bullet at the end.
//
// A long page draws only the rows near the window (and the one being typed in), with spacers
// for the rest, as the desktop does (outline/heights.rs): each row's height is measured once
// drawn and kept by bullet, rows not drawn yet are estimated (an image row from its picture's
// size), and the drawn range follows the window's scroll. Rows are memoized (Row.tsx), so a
// redraw only touches the rows that changed.
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Row as RowData } from "../core/protocol";
import { pendingFocus } from "../state/editing";
import { root, rows } from "../state/page";
import { addAtEnd } from "./actions";
import { focusRow } from "./caret";
import { Backlinks } from "./Backlinks";
import { Row } from "./Row";
import { imageFiles, insertImages } from "./images";

/** Pages with more rows than this draw only what is near the window. */
const VIRTUAL_FROM = 300;
/** Drawn beyond the window's edges, in px. */
const OVERSCAN = 800;
/** A text row of one line: 24 px line, 3 px above and below. */
const ROW = 30;

/** Measured heights, by bullet (and the picture, whose size changes a row's height). */
const heights = new Map<string, number>();
const keyOf = (row: RowData) => (row.image ? `${row.id} ${row.image}` : row.id);

function estimate(row: RowData, width: number): number {
  const known = heights.get(keyOf(row));
  if (known !== undefined) return known;
  if (!row.image || !row.width || !row.height) return ROW;
  return ROW + Math.min(row.height, (row.height * Math.min(width, row.width)) / row.width);
}

/** The first index whose row ends below `y`, by binary search over row tops. */
function indexAt(tops: Float64Array, y: number): number {
  let lo = 0;
  let hi = tops.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (tops[mid] <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** The index of the row whose text has the caret, if one does. */
function editingIndex(list: RowData[]): number {
  const active = document.activeElement;
  const id = active instanceof HTMLElement && active.isContentEditable ? (active.closest("li[data-id]") as HTMLElement | null)?.dataset.id : undefined;
  return id ? list.findIndex((row) => row.id === id) : -1;
}

export function Outline() {
  const list = rows.value;
  const ul = useRef<HTMLUListElement>(null);
  const [, redraw] = useState(0);
  const virtual = list.length > VIRTUAL_FROM;

  // Row tops (and the total) from what is known and estimated.
  const width = ul.current?.clientWidth ?? 700;
  const tops = new Float64Array(list.length + 1);
  if (virtual) {
    for (let i = 0; i < list.length; i++) tops[i + 1] = tops[i] + estimate(list[i], width);
  }

  // The range drawn: what is within OVERSCAN of the window.
  let start = 0;
  let end = list.length;
  if (virtual && ul.current) {
    const offset = ul.current.getBoundingClientRect().top + scrollY;
    const top = scrollY - offset - OVERSCAN;
    const bottom = scrollY + innerHeight - offset + OVERSCAN;
    start = indexAt(tops, Math.max(0, top));
    end = Math.min(list.length, indexAt(tops, Math.max(0, bottom)) + 1);
  } else if (virtual) {
    end = Math.min(list.length, Math.ceil((innerHeight + OVERSCAN) / ROW));
  }
  // The row being typed in stays drawn wherever it is.
  const editing = virtual ? editingIndex(list) : -1;
  const extra = editing >= 0 && (editing < start || editing >= end) ? editing : -1;
  const drawn: [RowData, number][] = [];
  for (let i = start; i < end; i++) drawn.push([list[i], i]);

  // Follow the window's scroll and size.
  useEffect(() => {
    if (!virtual) return;
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => redraw((n) => n + 1));
    };
    addEventListener("scroll", onScroll, { passive: true });
    addEventListener("resize", onScroll);
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("scroll", onScroll);
      removeEventListener("resize", onScroll);
    };
  }, [virtual]);

  // Measure the drawn rows; a height that changed redraws the spacers.
  useLayoutEffect(() => {
    if (!virtual || !ul.current) return;
    let changed = false;
    const drawnRows = new Map(drawn.map(([row]) => [row.id, row]));
    if (extra >= 0) drawnRows.set(list[extra].id, list[extra]);
    for (const li of Array.from(ul.current.children) as HTMLElement[]) {
      const row = li.dataset.id ? drawnRows.get(li.dataset.id) : undefined;
      if (!row) continue;
      const height = li.getBoundingClientRect().height;
      if (heights.get(keyOf(row)) !== height) {
        heights.set(keyOf(row), height);
        changed = true;
      }
    }
    if (changed) redraw((n) => n + 1);
  });

  // The caret goes where the last action asked, once its row is drawn: a row out of the
  // drawn range is scrolled to first.
  useLayoutEffect(() => {
    const id = pendingFocus.peek();
    if (!id) return;
    const index = list.findIndex((row) => row.id === id);
    if (virtual && index >= 0 && (index < start || index >= end) && index !== extra && ul.current) {
      const offset = ul.current.getBoundingClientRect().top + scrollY;
      scrollTo({ top: Math.max(0, offset + tops[index] - innerHeight / 3) });
      redraw((n) => n + 1);
      return;
    }
    pendingFocus.value = undefined;
    focusRow(id);
  });

  return (
    <>
      <ul
        ref={ul}
        class="rows"
        // Image files dropped below the bullets go at the end of the page.
        onDragOver={(event) => { if (event.dataTransfer?.types.includes("Files")) event.preventDefault(); }}
        onDrop={(event) => {
          const images = imageFiles(event.dataTransfer?.files);
          if (!images.length) return;
          event.preventDefault();
          void insertImages(images);
        }}
      >
        {virtual && start > 0 && <li class="rows-spacer" aria-hidden="true" style={{ height: `${tops[start] - (extra >= 0 && extra < start ? estimate(list[extra], width) : 0)}px` }} />}
        {extra >= 0 && extra < start && <Row key={list[extra].id} row={list[extra]} index={extra} />}
        {drawn.map(([row, index]) => (
          <Row key={row.id} row={row} index={index} />
        ))}
        {extra >= end && <Row key={list[extra].id} row={list[extra]} index={extra} />}
        {virtual && end < list.length && <li class="rows-spacer" aria-hidden="true" style={{ height: `${tops[list.length] - tops[end] - (extra >= end ? estimate(list[extra], width) : 0)}px` }} />}
      </ul>
      <AddForm />
      {root.value && <Backlinks id={root.value} />}
    </>
  );
}

function AddForm() {
  const input = useRef<HTMLInputElement>(null);
  const onSubmit = async (event: SubmitEvent) => {
    event.preventDefault();
    const value = input.current!.value.trim();
    if (!value) return;
    await addAtEnd(value);
    input.current!.value = "";
    input.current!.focus();
  };
  return (
    <form class="add" onSubmit={onSubmit}>
      <input ref={input} name="text" placeholder="New bullet" autocomplete="off" />
      <button>Add</button>
    </form>
  );
}
