// The page's rows, keyed by bullet, and the form that adds a bullet at the end.
import { useLayoutEffect, useRef } from "preact/hooks";
import { pendingFocus } from "../state/editing";
import { root, rows } from "../state/page";
import { addAtEnd } from "./actions";
import { focusRow } from "./caret";
import { Backlinks } from "./Backlinks";
import { Row } from "./Row";
import { imageFiles, insertImages } from "./images";

export function Outline() {
  const list = rows.value;
  // The caret goes where the last action asked, once its rows are in the DOM.
  useLayoutEffect(() => {
    const id = pendingFocus.peek();
    if (!id) return;
    pendingFocus.value = undefined;
    focusRow(id);
  });
  return (
    <>
      <ul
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
        {list.map((row, index) => (
          <Row key={row.id} row={row} index={index} />
        ))}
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
