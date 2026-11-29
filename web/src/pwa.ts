// Registers the Flowie offline service worker (`sw.js`).

const HOUR = 60 * 60 * 1000;

let registration: ServiceWorkerRegistration | undefined;
let checked = Date.now();

export function registerServiceWorker(): void {
  if (!import.meta.env.PROD || !("serviceWorker" in navigator)) return;
  const sw = navigator.serviceWorker;
  sw.register("sw.js")
    .then((reg) => {
      registration = reg;
    })
    .catch((error: unknown) => console.warn("Flowie: no offline page:", error));

  const check = () => {
    if (!registration || document.visibilityState !== "visible" || Date.now() - checked < HOUR) return;
    checked = Date.now();
    registration.update().catch(() => {
      // Offline: try again next time.
    });
  };
  document.addEventListener("visibilitychange", check);
  window.addEventListener("focus", check);
  setInterval(check, HOUR / 6);
}
