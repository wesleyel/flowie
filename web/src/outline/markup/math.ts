// Formulas, drawn with KaTeX (the desktop's math syntax), which is loaded on first use: until it
// is there, a formula shows its source and is drawn when it arrives.

type Katex = typeof import("./katex");

let katex: Katex | undefined;
let loading: Promise<void> | undefined;
/** Formulas waiting for KaTeX. */
const waiting = new Map<HTMLElement, { source: string; display: boolean }>();

/** Load KaTeX, if it isn't yet; resolves once it is (or failed to load, offline say). */
export function loadKatex(): Promise<void> {
  loading ??= import("./katex").then(
    (module) => {
      katex = module;
      for (const [element, { source, display }] of waiting) if (element.isConnected) draw(element, source, display);
      waiting.clear();
    },
    (error: unknown) => {
      console.warn("Flowie: could not load KaTeX:", error);
      // Try again the next time a formula is drawn.
      loading = undefined;
    },
  );
  return loading;
}

function draw(element: HTMLElement, source: string, display: boolean): void {
  element.classList.remove("pending");
  try {
    katex!.render(element, source, display);
  } catch {
    element.textContent = source;
  }
}

/** Draw formula `source` into `element`. */
export function renderMath(element: HTMLElement, source: string, display: boolean): void {
  if (katex) return draw(element, source, display);
  element.textContent = source;
  element.classList.add("pending");
  waiting.set(element, { source, display });
  void loadKatex();
}
