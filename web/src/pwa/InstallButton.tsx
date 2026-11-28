// The top bar's Install button, while the browser offers to install Flowie as an app (install.ts).
import { t } from "../i18n";
import { install, installable } from "./install";

export function InstallButton() {
  if (!installable.value) return null;
  return (
    <button id="install" class="pwa-install" title={t("web.pwa.install_title")} onClick={() => void install()}>
      {t("web.pwa.install")}
    </button>
  );
}
