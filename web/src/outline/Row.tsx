// One bullet: fold, drag handle, dot (open as a page), checkbox, text (and picture), star,
// remove. Drag the handle to reorder rows; ⌘⌥↑/↓ in the text also moves a bullet. Memoized
// on the row's fields.
import { memo } from "preact/compat";
import { useRef, useState } from "preact/hooks";
import { call } from "../core/rpc";
import type { Row as RowData } from "../core/protocol";
import { t } from "../i18n";
import { root } from "../state/page";
import { dropBullet, remove, setCompleted, toggleCollapsed, toggleStarred } from "./actions";
import { MoveTo } from "./MoveTo";
import { RowImage } from "./RowImage";
import { imageFiles, insertImages } from "./images";
import { RowText } from "./RowText";

interface Props {
  row: RowData;
  index: number;
}

function RowView({ row, index }: Props) {
  const [dragging, setDragging] = useState(false);
  const [dropOver, setDropOver] = useState(false);
  const [movingTo, setMovingTo] = useState(false);
  const liRef = useRef<HTMLLIElement>(null);

  const onDragStart = (event: DragEvent) => {
    event.dataTransfer!.setData("text/plain", row.id);
    event.dataTransfer!.effectAllowed = "move";
    setDragging(true);
  };

  const onDragEnd = () => setDragging(false);

  const onDragOver = (event: DragEvent) => {
    event.preventDefault();
    event.dataTransfer!.dropEffect = event.dataTransfer!.types.includes("Files") ? "copy" : "move";
    setDropOver(true);
  };

  const onDragLeave = () => setDropOver(false);

  const onDrop = async (event: DragEvent) => {
    event.preventDefault();
    event.stopPropagation();
    setDropOver(false);
    // Image files dropped on a bullet go after it.
    const images = imageFiles(event.dataTransfer?.files);
    if (images.length) return insertImages(images, row.id);
    const draggedId = event.dataTransfer?.getData("text/plain");
    if (!draggedId || draggedId === row.id) return;

    // Compute drop geometry: drop onto this row means "above".
    const li = liRef.current;
    const depth = row.depth;
    const aboveDepth = depth;
    const below = li?.nextElementSibling;
    const belowDepthAttr = below instanceof HTMLElement ? below.style.getPropertyValue("--depth") : undefined;
    const belowDepth = belowDepthAttr ? Number(belowDepthAttr) : undefined;

    const place = await call("dropPlace", {
      root: root.value,
      dragged: draggedId,
      above: row.id,
      aboveDepth,
      belowDepth,
      depth,
    });
    await dropBullet(draggedId, place);
  };

  const text = <RowText row={row} index={index} />;
  const cls = [
    "row",
    row.completed ? "done" : "",
    dragging ? "dragging" : "",
    dropOver ? "drop-over" : "",
  ].filter(Boolean).join(" ");

  return (
    <li
      ref={liRef}
      data-id={row.id}
      class={cls}
      style={{ "--depth": row.depth }}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={(e) => void onDrop(e)}
    >
      <span
        class="drag"
        draggable
        title="Drag to reorder"
        onDragStart={onDragStart}
        onDragEnd={onDragEnd}
        // Prevent focus stealing from the text.
        onMouseDown={(e) => e.preventDefault()}
      >
        ⠿
      </span>
      <button class="fold" disabled={!row.has_children} title={row.collapsed ? "Expand" : "Collapse"} onClick={() => void toggleCollapsed(row)}>
        {row.has_children ? (row.collapsed ? "▸" : "▾") : ""}
      </button>
      <a class="dot" href={`#${row.id}`} title="Open as a page">
        •
      </a>
      <input type="checkbox" checked={row.completed} onChange={(event) => void setCompleted(row, event.currentTarget.checked)} />
      {row.image ? (
        <span class="body">
          {text}
          <RowImage name={row.image} text={row.text} />
        </span>
      ) : (
        text
      )}
      <button class={row.starred ? "star on" : "star"} title={row.starred ? "Unstar" : "Star"} onClick={() => void toggleStarred(row)}>
        {row.starred ? "★" : "☆"}
      </button>
      <button
        class="move-to-btn"
        title={t("slash.move")}
        onClick={() => setMovingTo((v) => !v)}
      >
        →
      </button>
      <button class="remove" title="Move to Trash" onClick={() => void remove(row)}>
        ×
      </button>
      {movingTo && (
        <MoveTo id={row.id} onDone={() => setMovingTo(false)} />
      )}
    </li>
  );
}

function sameRow(a: RowData, b: RowData): boolean {
  return (Object.keys(a) as (keyof RowData)[]).every((key) => a[key] === b[key]);
}

export const Row = memo(RowView, (prev, next) => prev.index === next.index && sameRow(prev.row, next.row));
