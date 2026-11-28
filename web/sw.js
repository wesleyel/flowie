// Keeps the page's own files so Flowie opens, and installs as an app, without the network; the
// outline itself is in OPFS. The build (vite.config.ts) fills in FILES, the files it wrote to keep
// ahead of time, and VERSION, a hash of everything it wrote: each build is a new worker with its
// own cache.
//
// - The build's files come from this version's cache first, so the page, its chunks, worker and
//   wasm always belong to the same build, and a chunk loaded late (KaTeX) is there offline.
// - Opening the app (a navigation) answers with the cached page; an address that is not the
//   app's own goes to the network, falling back to the cached page offline.
// - Anything else of this site's comes from the network; a built file the list left out (an old
//   font format) is kept once fetched. The sync API (/v1/) is never cached.
// - A new version installs next to the running one and waits: the page (src/pwa/) offers to
//   reload, and sends "skip-waiting" when the user agrees. Activating drops older caches.
const FILES = self.__FLOWIE_FILES__;
const CACHE = `flowie-${self.__FLOWIE_VERSION__}`;
const SHELL = new URL("./", self.registration.scope).href;
const ASSETS = new URL("./assets/", self.registration.scope).href;

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(FILES)));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((key) => key.startsWith("flowie-") && key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("message", (event) => {
  if (event.data?.type === "skip-waiting") self.skipWaiting();
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== location.origin || /\/v1\//.test(url.pathname)) return;
  event.respondWith(request.mode === "navigate" ? navigate(request) : file(request, event));
});

/** The app's page from the cache (whatever its query or fragment), other pages from the network. */
async function navigate(request) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request, { ignoreSearch: true });
  if (cached) return followed(cached);
  try {
    return await fetch(request);
  } catch (error) {
    const shell = await cache.match(SHELL);
    if (shell) return followed(shell);
    throw error;
  }
}

/** A cached page the server reached by a redirect, as a plain response: navigations refuse redirected ones. */
function followed(response) {
  if (!response.redirected) return response;
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers: response.headers });
}

/** A file from this version's cache, or fetched (a built file under assets/ is then kept). */
async function file(request, event) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request);
  if (cached) return typed(cached, request.url);
  try {
    const response = await fetch(request);
    if (response.ok && response.type === "basic" && request.url.startsWith(ASSETS)) {
      const copy = response.clone();
      event.waitUntil(cache.put(request, copy));
    }
    return typed(response, request.url);
  } catch (error) {
    const fallback = await cache.match(request, { ignoreSearch: true });
    if (fallback) return typed(fallback, request.url);
    throw error;
  }
}

/**
 * The response, labelled application/wasm when it is a .wasm file served under another type:
 * WebAssembly.instantiateStreaming refuses anything else, and some static hosts get it wrong.
 */
function typed(response, url) {
  if (!new URL(url).pathname.endsWith(".wasm") || response.headers.get("content-type")?.startsWith("application/wasm")) return response;
  const headers = new Headers(response.headers);
  headers.set("content-type", "application/wasm");
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
}
