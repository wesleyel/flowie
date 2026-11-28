// The small note at the bottom of the window when a new version of Flowie is ready: Reload
// switches to it (update.ts), Later hides the note until the next one.
import { t } from "../i18n";
import { applyUpdate, updateReady } from "./update";

export function UpdateToast() {
  if (!updateReady.value) return null;
  return (
    <div class="pwa-toast" role="status">
      <span>{t("web.pwa.update_ready")}</span>
      <button class="pwa-primary" onClick={() => void applyUpdate()}>
        {t("web.pwa.reload")}
      </button>
      <button onClick={() => (updateReady.value = false)}>{t("web.pwa.later")}</button>
    </div>
  );
}
