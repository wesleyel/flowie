// Installing Flowie as an app: browsers that offer it (Chromium) send `beforeinstallprompt`,
// kept here so the top bar can show its own Install button instead; it goes once installed or when
// already running as the app. Safari has no prompt (Share → Add to Home Screen / Add to Dock), so
// nothing shows there.
import { signal } from "@preact/signals";

interface BeforeInstallPromptEvent extends Event {
  prompt(): Promise<void>;
  readonly userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

/** The browser will install Flowie when asked. */
export const installable = signal(false);

let offered: BeforeInstallPromptEvent | undefined;

const standalone = matchMedia("(display-mode: standalone)");

window.addEventListener("beforeinstallprompt", (event) => {
  event.preventDefault();
  offered = event as BeforeInstallPromptEvent;
  installable.value = !standalone.matches;
});

window.addEventListener("appinstalled", () => {
  offered = undefined;
  installable.value = false;
});

standalone.addEventListener("change", () => {
  if (standalone.matches) installable.value = false;
});

/** Show the browser's install dialog. */
export async function install(): Promise<void> {
  const event = offered;
  if (!event) return;
  // A prompt shows once; the browser sends a new one if it may ask again.
  offered = undefined;
  installable.value = false;
  await event.prompt();
  await event.userChoice;
}
