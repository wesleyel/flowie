// The top bar: title, search (with saved searches dropdown), today's journal page,
// hide-completed toggle, sync status, and jump-to-page (⌘P).
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import { openToday, search } from "../state/page";
import { t } from "../i18n";
import { isMac, shortcutLabel } from "../app/shortcuts";
import { openSettings } from "../settings/state";
import { InstallButton } from "../pwa";
import { phase, status, statusTitle } from "../state/session";
import { JumpTo } from "../outline/JumpTo";

export function Header() {
  const ready = () => phase.value === "ready";
  const [jumpOpen, setJumpOpen] = useState(false);
  const [savedSearches, setSavedSearches] = useState<string[]>([]);
  const [showSaved, setShowSaved] = useState(false);
  const [hideCompleted, setHideCompleted] = useState(false);

  useEffect(() => {
    if (phase.value !== "ready") return;
    void call("savedSearches", {}).then(setSavedSearches);
    void call("hideCompleted", {}).then(setHideCompleted);
  }, [phase.value]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "p" && !event.shiftKey && !event.altKey) {
        if (phase.value !== "ready") return;
        event.preventDefault();
        setJumpOpen((v) => !v);
      }
    };
    addEventListener("keydown", handler);
    return () => removeEventListener("keydown", handler);
  }, []);

  const toggleHideCompleted = async () => {
    const next = !hideCompleted;
    setHideCompleted(next);
    await call("setHideCompleted", { hide: next });
    const { refresh } = await import("../state/page");
    await refresh();
  };

  const applySearch = (q: string) => {
    const field = document.getElementById("search") as HTMLInputElement | null;
    if (field) field.value = q;
    search(q);
    setShowSaved(false);
  };

  const jumpLabel = isMac ? "⌘P" : "Ctrl+P";

  return (
    <>
      <header>
        <h1>Flowie</h1>
        <div class="search-wrap">
          <input
            id="search"
            type="search"
            placeholder={t("common.search")}
            aria-label={t("common.search")}
            autocomplete="off"
            onInput={(event) => { if (ready()) search(event.currentTarget.value); }}
            onFocus={() => { if (savedSearches.length) setShowSaved(true); }}
            onBlur={() => setTimeout(() => setShowSaved(false), 150)}
          />
          {showSaved && savedSearches.length > 0 && (
            <ul class="saved-searches" role="listbox" aria-label="Saved searches">
              {savedSearches.map((q) => (
                <li key={q} role="option" onMouseDown={() => applySearch(q)} class="saved-search-item">
                  {q}
                </li>
              ))}
            </ul>
          )}
        </div>
        <button id="today" onClick={() => void (ready() && openToday())}>
          {t("slash.today")}
        </button>
        <button id="calendar" title={t("web.pages.calendar.title")} onClick={() => window.dispatchEvent(new CustomEvent("flowie:calendar"))}>▦</button>
        <button id="trash" title={t("web.pages.trash.title")} onClick={() => window.dispatchEvent(new CustomEvent("flowie:trash"))}>♲</button>
        <button id="files" title={t("web.files.title")} onClick={() => window.dispatchEvent(new CustomEvent("flowie:files"))}>⇅</button>
        <button
          id="hide-completed"
          title={hideCompleted ? t("web.ui.show_completed") : t("web.ui.hide_completed")}
          aria-pressed={hideCompleted}
          class={hideCompleted ? "on" : ""}
          onClick={() => void toggleHideCompleted()}
        >
          {hideCompleted ? "☑" : "☐"}
        </button>
        <button
          id="jump"
          title={jumpLabel}
          aria-label={t("common.search")}
          onClick={() => setJumpOpen((v) => !v)}
        >
          {jumpLabel}
        </button>
        <span id="status" title={statusTitle.value}>
          {status.value}
        </span>
        <InstallButton />
        <button id="settings" title={t("settings.heading") + " (" + shortcutLabel("settings") + ")"} aria-label={t("settings.heading")} onClick={() => openSettings()}>
          ⚙
        </button>
      </header>
      {jumpOpen && <JumpTo onDone={() => setJumpOpen(false)} />}
    </>
  );
}
