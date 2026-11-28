// Flowie as an installable app (PWA): the service worker and its updates (update.ts,
// UpdateToast), the install button (install.ts, InstallButton), the manifest's shortcuts
// (launch.ts), and room for notches and the home indicator (pwa.css, which main.tsx imports after
// the app's styles). The manifest, icons and sw.js are in web/public, web/pwa-icons.ts and web/sw.js.
import "./install";
import { handleLaunch } from "./launch";
import { registerWorker } from "./update";

export { InstallButton } from "./InstallButton";
export { UpdateToast } from "./UpdateToast";

export function startPwa(): void {
  registerWorker();
  handleLaunch();
}
