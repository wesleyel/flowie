// A row's text: formatted from its markup runs while the caret is elsewhere, its source while
// it is being edited (the desktop shows markup characters only on the bullet being edited), with
// the line's formulas previewed under it. The DOM text is the source while the caret is in it:
// a draw of the page never writes into the row being edited, so typing and the caret are left
// alone.
//
// Clicking the formatted text edits it with the caret at the same place in the source; clicking
// a link, tag, mention or date follows it instead (⌘- or Ctrl-click edits there).
//
// While editing: `/` at the start of text opens the slash command menu; `#` or `@` opens tag
// completion; ⌘B/I/E/M and ⌘Shift-Y toggle inline formats; a non-collapsed selection shows the
// floating format bar.
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import type { Row } from "../core/protocol";
import { rows } from "../state/page";
import { follow, indent, moveDown, moveUp, newAfter, remove, removeEmpty, saveText, setCompleted, setEditing, setKind, toggleCollapsed } from "./actions";
import { matches } from "../app/keymap";
import { focusRow, getOffsets, holdTyping, placeCaret } from "./caret";
import { Completion, completionQuery } from "./Completion";
import { FormatBar, handleFormatKey } from "./FormatBar";
import { clickAt, renderRich, sourceAt } from "./markup/render";
import { loadRuns, runsFor } from "./markup/runs";
import { formulas as formulasOf, type Click } from "./markup/segments";
import { MathPreview, type Formula } from "./MathPreview";
import { SlashMenu, type SlashCommand } from "./SlashMenu";
import { imageFiles, insertImages } from "./images";
import { chooseFiles } from "../pages/Files";
import "./rich.css";

function sameFormulas(a: Formula[], b: Formula[]): boolean {
  return a.length === b.length && a.every((f, i) => f.source === b[i].source && f.display === b[i].display);
}

export function RowText({ row, index }: { row: Row; index: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  /** The text the worker has, so leaving an unchanged row saves nothing. */
  const saved = useRef(row.text);
  saved.current = row.text;
  /** Whether the row is being edited (its source is shown, and is the DOM's text). */
  const editing = useRef(false);
  /** The text the element shows when not edited, and whether it is drawn formatted yet. */
  const want = useRef<string | undefined>(undefined);
  const formatted = useRef(false);
  /** The link, tag or date a press started on, followed if the click ends on it too. */
  const pressed = useRef<Click | undefined>(undefined);
  const [formulas, setFormulas] = useState<Formula[]>([]);
  /** Slash menu: undefined = closed, string = filter query (may be empty). */
  const [slashQuery, setSlashQuery] = useState<string | undefined>(undefined);
  /** Tag/mention completion query, or undefined when closed. */
  const [completion, setCompletion] = useState<string | undefined>(undefined);
  /** Whether a non-empty selection is active (shows the format bar). */
  const [hasSelection, setHasSelection] = useState(false);

  /** Show `text` formatted (as source until its runs arrive). */
  const show = (text: string) => {
    const element = ref.current;
    if (!element || editing.current) return;
    if (want.current === text && formatted.current) return;
    want.current = text;
    const runs = runsFor(text);
    if (runs) {
      renderRich(element, text, runs);
      formatted.current = true;
      return;
    }
    if (formatted.current || element.textContent !== text) element.textContent = text;
    formatted.current = false;
    void loadRuns([text]).then(() => {
      if (want.current === text) show(text);
    });
  };

  // Show the worker's text, unless the row is being edited.
  useLayoutEffect(() => show(row.text));

  const current = () => ref.current!.textContent ?? "";
  /** Save `text` (sent at once, before anything the caller does next). */
  const save = async (text = current()) => {
    if (text === saved.current) return;
    await saveText(row.id, text);
    saved.current = text;
  };

  /** Preview the formulas of `text`, the source being typed. */
  const preview = (text: string) => {
    const apply = () => {
      const runs = runsFor(text);
      if (!editing.current || current() !== text || !runs) return;
      const next = formulasOf(text, runs);
      setFormulas((prev) => (sameFormulas(prev, next) ? prev : next));
    };
    if (!text.includes("$")) setFormulas((prev) => (prev.length ? [] : prev));
    else if (runsFor(text)) apply();
    else void loadRuns([text]).then(apply);
  };

  /** Update the slash/completion/selection overlay state from current DOM. */
  const updateOverlays = (text: string) => {
    // Check selection for format bar.
    const offsets = getOffsets(ref.current!);
    setHasSelection(!!offsets && offsets.start !== offsets.end);

    // Slash menu: `/` (or `、` from a Chinese input method) at position 0.
    const slashMatch = /^[/、](.*)$/.exec(text);
    if (slashMatch !== null) {
      setSlashQuery(slashMatch[1]);
      setCompletion(undefined);
      return;
    }
    setSlashQuery(undefined);

    // Tag/mention completion.
    const caretOffset = offsets?.end ?? text.length;
    const compQ = completionQuery(text, caretOffset);
    setCompletion(compQ);
  };

  const onFocus = () => {
    const element = ref.current!;
    if (editing.current) return; // The window came back with the caret still here.
    editing.current = true;
    if (formatted.current) {
      element.textContent = want.current ?? row.text;
      formatted.current = false;
      placeCaret(element, element.textContent.length);
    }
    void setEditing(row.id);
    preview(current());
  };

  const onBlur = async () => {
    const element = ref.current!;
    const text = current();
    const saving = save(text);
    // The window lost focus with the caret here: it comes back to the same place.
    if (document.activeElement === element) return saving;
    editing.current = false;
    setFormulas([]);
    setSlashQuery(undefined);
    setCompletion(undefined);
    setHasSelection(false);
    show(text);
    await saving;
    await setEditing(undefined);
  };

  const onMouseDown = (event: MouseEvent) => {
    const element = ref.current!;
    pressed.current = undefined;
    if (editing.current || !formatted.current || event.button !== 0) return;
    event.preventDefault();
    const click = clickAt(event.target);
    if (click && !(event.metaKey || event.ctrlKey)) {
      pressed.current = click;
      return;
    }
    const offset = sourceAt(element, event.clientX, event.clientY, (want.current ?? "").length);
    element.focus();
    placeCaret(element, offset);
  };

  const onClick = (event: MouseEvent) => {
    const click = pressed.current;
    pressed.current = undefined;
    if (event.target instanceof Element && event.target.closest("a")) event.preventDefault();
    if (click && clickAt(event.target) === click) follow(click);
  };

  const onKeyDown = async (event: KeyboardEvent) => {
    // Escape closes slash menu or completion.
    if (event.key === "Escape") {
      if (slashQuery !== undefined || completion !== undefined) {
        event.preventDefault();
        setSlashQuery(undefined);
        setCompletion(undefined);
        return;
      }
    }

    // Format shortcuts (⌘B/I/E/M, ⌘Shift-Y).
    if (handleFormatKey(event, ref.current!, (text) => {
      saved.current = text; // mark new text; save on blur
      preview(text);
      updateOverlays(text);
    })) return;

    const move = async (to: Row | undefined) => {
      if (!to) return;
      holdTyping();
      await save();
      focusRow(to.id);
    };
    const key = (id: string) => matches(id, event);
    if (key("complete")) {
      event.preventDefault();
      await save();
      await setCompleted(row, !row.completed);
    } else if (key("newline") && !event.isComposing) {
      event.preventDefault();
      setSlashQuery(undefined);
      setCompletion(undefined);
      const text = current();
      holdTyping();
      await save(text);
      await newAfter(row);
    } else if (key("indent") || key("outdent")) {
      event.preventDefault();
      await save();
      await indent(row, key("outdent"));
    } else if (event.key === "Backspace" && !event.metaKey && !event.ctrlKey && !current() && !row.has_children) {
      event.preventDefault();
      holdTyping();
      await removeEmpty(row, index);
    } else if (key("delete-bullet")) {
      event.preventDefault();
      await save();
      await remove(row);
    } else if (key("move-up")) {
      event.preventDefault();
      await save();
      await moveUp(row);
    } else if (key("move-down")) {
      event.preventDefault();
      await save();
      await moveDown(row);
    } else if (key("collapse") || key("expand")) {
      event.preventDefault();
      if (row.has_children && row.collapsed !== key("collapse")) {
        await save();
        await toggleCollapsed(row);
        focusRow(row.id);
      }
    } else if (event.key === "ArrowUp" && !event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      await move(rows.value[index - 1]);
    } else if (event.key === "ArrowDown" && !event.shiftKey && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      await move(rows.value[index + 1]);
    }
  };

  const onInput = () => {
    const text = current();
    preview(text);
    updateOverlays(text);
  };

  const onSelectionChange = () => {
    if (!editing.current) return;
    const offsets = getOffsets(ref.current!);
    setHasSelection(!!offsets && offsets.start !== offsets.end);
  };

  // Track selection changes from mouse drags.
  useLayoutEffect(() => {
    document.addEventListener("selectionchange", onSelectionChange);
    return () => document.removeEventListener("selectionchange", onSelectionChange);
  }, []);

  const onSlashSelect = (cmd: SlashCommand) => {
    const element = ref.current!;
    setSlashQuery(undefined);
    if (cmd.type === "format") {
      // Replace the `/query` with an empty string, then toggle the format wrapper.
      element.textContent = "";
      element.focus();
      placeCaret(element, 0);
      // Insert format markers around an empty selection so user types inside them.
      const markers: Record<string, string> = {
        bold: "****", italic: "__", strike: "~~~~", code: "``", highlight: "==  ==", math: "$$",
      };
      const m = markers[cmd.format];
      if (m) {
        const half = Math.floor(m.length / 2);
        element.textContent = m;
        placeCaret(element, half);
      }
    }
    if (cmd.type === "image") {
      // The `/query` goes, so the now empty bullet takes the image.
      element.textContent = "";
      chooseFiles(async (files) => {
        await save("");
        await insertImages(imageFiles(files), row.id);
      }, "image/png,image/jpeg,image/gif,image/webp");
    }
    if (cmd.type === "kind") {
      element.textContent = "";
      void (async () => {
        await save("");
        await setKind(row, cmd.kind);
      })();
    }
  };

  /** Pasted image files become image bullets here (into this bullet when it is empty). */
  const onPaste = async (event: ClipboardEvent) => {
    const files = imageFiles(event.clipboardData?.files);
    if (!files.length) return;
    event.preventDefault();
    await save();
    await insertImages(files, row.id);
  };

  const onCompletionSelect = (label: string) => {
    const element = ref.current!;
    setCompletion(undefined);
    const text = current();
    const offsets = getOffsets(element);
    const offset = offsets?.end ?? text.length;
    // Replace the word being typed (#word…) with the chosen label.
    const before = text.slice(0, offset);
    const wordMatch = /(^|\s)([#@]\S*)$/.exec(before);
    if (wordMatch) {
      const wordStart = before.length - wordMatch[2].length;
      const newText = text.slice(0, wordStart) + label + text.slice(offset);
      element.textContent = newText;
      placeCaret(element, wordStart + label.length);
    }
    element.focus();
  };

  return (
    <span class="rich-line">
      <span
        ref={ref}
        class="text"
        contentEditable
        onFocus={onFocus}
        onBlur={onBlur}
        onMouseDown={onMouseDown}
        onClick={onClick}
        onInput={onInput}
        onKeyDown={onKeyDown}
        onPaste={(event) => void onPaste(event)}
      />
      <MathPreview formulas={formulas} />
      {slashQuery !== undefined && (
        <SlashMenu
          query={slashQuery}
          onSelect={onSlashSelect}
          onDismiss={() => setSlashQuery(undefined)}
        />
      )}
      {completion !== undefined && (
        <Completion
          query={completion}
          excludeId={row.id}
          onSelect={onCompletionSelect}
          onDismiss={() => setCompletion(undefined)}
        />
      )}
      {hasSelection && slashQuery === undefined && completion === undefined && (
        <FormatBar
          element={ref.current!}
          onFormatted={(text) => {
            saved.current = text;
            preview(text);
          }}
        />
      )}
    </span>
  );
}
