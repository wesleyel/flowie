// KaTeX and its stylesheet, loaded by math.ts the first time a formula is drawn, so pages without
// math never fetch it. The stylesheet's fonts are rewritten to the woff2 files alone (every
// browser that runs Flowie reads woff2), which the build copies into dist/assets like any other
// file, so the service worker keeps them for offline use and the .woff/.ttf copies stay out.
import katex from "katex";
import css from "katex/dist/katex.min.css?raw";

const fonts = import.meta.glob<string>("/node_modules/katex/dist/fonts/*.woff2", { eager: true, query: "?url", import: "default" });
const urls = new Map(Object.entries(fonts).map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1), url]));

const style = document.createElement("style");
style.dataset.katex = "";
style.textContent = css.replace(/src:url\(fonts\/([\w-]+\.woff2)\)[^;}]*/g, (whole, name: string) => {
  const url = urls.get(name);
  return url ? `src:url(${url}) format("woff2")` : whole;
});
document.head.append(style);

/** Draw `source` into `element`; a formula KaTeX can't read is shown as its source, in red. */
export function render(element: HTMLElement, source: string, display: boolean): void {
  katex.render(source, element, { displayMode: display, throwOnError: false, output: "htmlAndMathml" });
}
