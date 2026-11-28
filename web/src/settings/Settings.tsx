// Settings, as a sheet over the page: a tab list and the open tab (⌘, opens it; Esc, the close
// button or a click outside closes it). On a phone the tab list runs across the top.
import { useEffect, useRef } from "preact/hooks";
import { t } from "../i18n";
import { closeSettings, settingsTab } from "./state";
import { tabs } from "./tabs";

export function Settings() {
  const dialog = useRef<HTMLDialogElement>(null);
  const open = settingsTab.value;
  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (open && !element.open) element.showModal();
    else if (!open && element.open) element.close();
  }, [open]);
  const current = tabs.find((tab) => tab.id === open) ?? tabs[0];
  return (
    <dialog
      ref={dialog}
      class="settings"
      onClose={closeSettings}
      // A click on the backdrop lands on the dialog itself, outside its card.
      onClick={(event) => {
        if (event.target === event.currentTarget) closeSettings();
      }}
      aria-label={t("settings.heading")}
    >
      {open && (
        <div class="settings-card">
          <nav class="settings-tabs" role="tablist" aria-label={t("settings.heading")}>
            <div class="settings-heading">{t("settings.heading")}</div>
            {tabs.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={tab === current}
                class={tab === current ? "on" : ""}
                onClick={() => (settingsTab.value = tab.id)}
              >
                {t(tab.title)}
              </button>
            ))}
          </nav>
          <section class="settings-body" role="tabpanel">
            {current ? <current.component /> : null}
          </section>
          <button type="button" class="settings-close" title={t("web.ui.close")} aria-label={t("web.ui.close")} onClick={closeSettings}>
            ×
          </button>
        </div>
      )}
    </dialog>
  );
}
