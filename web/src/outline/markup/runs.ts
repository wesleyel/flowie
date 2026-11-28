// The markup runs of bullets' texts, from the worker (flowie-wasm's `markup`), kept by text so a
// text is parsed once however often it is drawn. Texts asked for in the same tick go to the
// worker in one call; a text with none of markup's characters is plain without asking.
import { call } from "../../core/rpc";
import type { MarkupRun } from "../../core/protocol";

export type { MarkupRun };

/** Texts kept at most; the oldest are dropped first. */
const LIMIT = 20_000;
const cache = new Map<string, MarkupRun[]>();
const loading = new Map<string, Promise<void>>();
let queue: { text: string; done: () => void; fail: (error: unknown) => void }[] = [];

/** Every markup starts with one of these (flowie-core's markup.rs). */
const MARKUP = /[*_~`[#@$={\\]|https?:\/\/|\d{4}-\d\d-\d\d/;

function plain(text: string): MarkupRun[] {
  const run: MarkupRun = { start: 0, end: text.length, kind: { type: "text" }, bold: false, italic: false, strike: false, highlight: false, color: null };
  return text ? [run] : [];
}

/** `text`'s runs, if known (plain text always is). */
export function runsFor(text: string): MarkupRun[] | undefined {
  return MARKUP.test(text) ? cache.get(text) : plain(text);
}

/** Whether some of these texts' known runs are math. */
export function hasMath(texts: string[]): boolean {
  return texts.some((text) => runsFor(text)?.some((run) => run.kind.type === "math"));
}

async function flush(): Promise<void> {
  const batch = queue;
  queue = [];
  try {
    const runs = await call("markup", { texts: batch.map((item) => item.text) });
    batch.forEach((item, i) => {
      cache.set(item.text, runs[i]);
      loading.delete(item.text);
      item.done();
    });
    for (const text of cache.keys()) {
      if (cache.size <= LIMIT) break;
      cache.delete(text);
    }
  } catch (error) {
    for (const item of batch) {
      loading.delete(item.text);
      item.fail(error);
    }
  }
}

/** Fetch the runs of those of `texts` not known yet. */
export function loadRuns(texts: Iterable<string>): Promise<void> {
  const waits: Promise<void>[] = [];
  for (const text of texts) {
    if (runsFor(text)) continue;
    let wait = loading.get(text);
    if (!wait) {
      wait = new Promise<void>((done, fail) => {
        if (!queue.length) queueMicrotask(() => void flush());
        queue.push({ text, done, fail });
      });
      loading.set(text, wait);
    }
    waits.push(wait);
  }
  return Promise.all(waits).then(() => undefined);
}
