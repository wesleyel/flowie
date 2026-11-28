// A bullet's text as it is shown when not being edited: its markup runs turned into what is
// drawn, markers left out. Each piece keeps the source range it shows, so a click on the
// formatted text can put the caret at the same place in the source. No DOM here (tested by
// web/test/segments.test.ts under Node).
import type { MarkupRun } from "../../core/protocol";

/** markup::COLORS, in order. */
export const COLORS = ["red", "orange", "yellow", "green", "blue", "purple", "gray"] as const;

/** What a click on a piece does. */
export type Click = { type: "url"; url: string } | { type: "bullet"; id: string } | { type: "search"; query: string };

/** Text shown as is: `start..end` of the source, which is the text drawn. */
export interface TextSegment {
  type: "text";
  start: number;
  end: number;
  /** CSS classes for its style and kind (rich.css). */
  classes: string[];
  click?: Click;
}

/** A formula: the whole `$…$` or `$$…$$` (`start..end`), drawn from `source`. */
export interface MathSegment {
  type: "math";
  start: number;
  end: number;
  source: string;
  display: boolean;
}

export type Segment = TextSegment | MathSegment;

function styleClasses(run: MarkupRun): string[] {
  const classes: string[] = [];
  if (run.bold) classes.push("b");
  if (run.italic) classes.push("i");
  if (run.strike) classes.push("s");
  if (run.highlight) classes.push("hl");
  if (run.color !== null && COLORS[run.color]) classes.push(`c-${COLORS[run.color]}`);
  return classes;
}

/** The LaTeX of a math run: inside its `$` or `$$`. */
export function mathSource(text: string, run: MarkupRun): string {
  const fence = run.kind.type === "math" && run.kind.display ? 2 : 1;
  return text.slice(run.start + fence, run.end - fence);
}

/** The formulas of `text`, for the preview under the bullet being edited. */
export function formulas(text: string, runs: MarkupRun[]): { source: string; display: boolean }[] {
  return runs.flatMap((run) => (run.kind.type === "math" ? [{ source: mathSource(text, run), display: run.kind.display }] : []));
}

/** What `text` shows, from its `runs`. */
export function segments(text: string, runs: MarkupRun[]): Segment[] {
  const out: Segment[] = [];
  for (const run of runs) {
    const { kind } = run;
    if (kind.type === "marker" || run.end <= run.start) continue;
    if (kind.type === "math") {
      out.push({ type: "math", start: run.start, end: run.end, source: mathSource(text, run), display: kind.display });
      continue;
    }
    const classes = styleClasses(run);
    let click: Click | undefined;
    const shown = text.slice(run.start, run.end);
    switch (kind.type) {
      case "code":
        classes.push("code");
        break;
      case "link":
        classes.push(kind.bullet ? "link bullet" : "link");
        if (kind.bullet) click = { type: "bullet", id: kind.bullet };
        else if (!kind.url.startsWith("flowie:")) click = { type: "url", url: kind.url };
        break;
      case "tag":
      case "mention":
        classes.push("tag");
        click = { type: "search", query: shown };
        break;
      case "date":
        classes.push("date");
        click = { type: "search", query: `date:${shown}` };
        break;
    }
    out.push({ type: "text", start: run.start, end: run.end, classes, click });
  }
  return out;
}

/** The source offset of a point `offset` code units into `segment` (a formula: its start for
 * 0, else its end). */
export function sourceOffset(segment: Segment, offset: number): number {
  if (segment.type === "math") return offset <= 0 ? segment.start : segment.end;
  return Math.min(segment.end, segment.start + Math.max(0, offset));
}

/** The source offset of `offset` in the formatted text, where a formula counts as one
 * character; past the end is the source's end. */
export function toSource(segments: Segment[], offset: number, sourceLength: number): number {
  let at = 0;
  for (const segment of segments) {
    const length = segment.type === "math" ? 1 : segment.end - segment.start;
    if (offset <= at + length) return sourceOffset(segment, offset - at);
    at += length;
  }
  return sourceLength;
}

/** A web address to open: http(s), mailto and tel as they are; one without a scheme as
 * https; anything else (javascript:, data:…) not at all. */
export function safeUrl(url: string): string | undefined {
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(url)?.[1]?.toLowerCase();
  if (!scheme) return `https://${url}`;
  return ["http", "https", "mailto", "tel"].includes(scheme) ? url : undefined;
}
