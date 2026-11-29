// Settings → Shortcuts, as on the desktop: every command the browser has, by group, with its
// keys. Click a key to record another in its place, + to add one; while recording, the next
// key press or mouse side button is taken, Esc cancels and Backspace removes the key. Keys a
// browser keeps for itself can't be recorded (keymap.ts `reserved`), keys two commands share
// are marked, and a rebound command can go back to its defaults.
import { useLayoutEffect, useState } from "preact/hooks";
import { BINDINGS, GROUPS, conflicts, defaults, keyText, keysFor, label, mouseStrokeOf, overrides, reserved, resetKeys, setKeys, strokeOf } from "../../app/keymap";
import { t } from "../../i18n";
import { PageTitle } from "../controls";
import type { SettingsTab } from "../tabs";

/** What is being recorded: command `id`'s key at `index`, or a new one at its end. */
interface Recording {
  id: string;
  index: number;
}

const LONE = new Set(["Shift", "Control", "Alt", "Meta", "CapsLock", "Fn"]);

function Shortcuts() {
  const [query, setQuery] = useState("");
  const [recording, setRecording] = useState<Recording | null>(null);
  const [warning, setWarning] = useState("");
  overrides.value; // Draw again when keys change.

  const put = (stroke: string | null) => {
    if (!recording) return;
    const { id, index } = recording;
    const keys = [...keysFor(id)];
    if (stroke === null) keys.splice(index, 1);
    else keys.splice(index, 1, stroke);
    setKeys(id, [...new Set(keys)]);
    setRecording(null);
  };

  useLayoutEffect(() => {
    if (!recording) return;
    // Before the page's shortcuts and the dialog's own Esc.
    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (LONE.has(event.key)) return;
      const plain = !(event.metaKey || event.ctrlKey || event.altKey || event.shiftKey);
      if (plain && event.key === "Escape") return setRecording(null);
      if (plain && event.key === "Backspace") return put(null);
      const stroke = strokeOf(event);
      if (!stroke) return;
      if (reserved(stroke)) {
        setWarning(t("web.keys.reserved", { keys: keyText(stroke) }));
        return;
      }
      setWarning("");
      put(stroke);
    };
    const onMouse = (event: MouseEvent) => {
      const stroke = mouseStrokeOf(event);
      if (!stroke) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      put(stroke);
    };
    addEventListener("keydown", onKey, true);
    addEventListener("mouseup", onMouse, true);
    return () => {
      removeEventListener("keydown", onKey, true);
      removeEventListener("mouseup", onMouse, true);
    };
  }, [recording]);

  const q = query.trim().toLowerCase();
  const shown = BINDINGS.filter((b) => b.web && (!q || label(b.id).toLowerCase().includes(q) || keysFor(b.id).some((k) => keyText(k).toLowerCase().includes(q))));
  const changed = Object.keys(overrides.value).length > 0;

  return (
    <>
      <PageTitle>{t("settings.shortcuts.title")}</PageTitle>
      <div class="keys-toolbar">
        <input type="search" placeholder={t("settings.shortcuts.search")} value={query} onInput={(event) => setQuery(event.currentTarget.value)} />
        <button type="button" disabled={!changed} onClick={() => resetKeys()}>
          {t("settings.shortcuts.reset_all")}
        </button>
      </div>
      <p class="settings-hint keys-hint">
        {recording ? t("settings.shortcuts.recording_hint", { backspace: "Backspace" }) : t("settings.shortcuts.hint")}
      </p>
      {warning && <p class="keys-warning" role="alert">{warning}</p>}
      {!shown.length && <p class="settings-hint">{t("settings.shortcuts.no_match", { query })}</p>}
      {GROUPS.map((group) => {
        const rows = shown.filter((b) => b.group === group);
        if (!rows.length) return null;
        return (
          <section class="keys-group" key={group}>
            <h3>{t(`group.${group}`)}</h3>
            {rows.map(({ id }) => {
              const keys = keysFor(id);
              const rebound = id in overrides.value && JSON.stringify(overrides.value[id]) !== JSON.stringify(defaults(id));
              return (
                <div class="keys-row" key={id}>
                  <span class="keys-label">{label(id)}</span>
                  <span class="keys-chips">
                    {keys.map((key, index) => {
                      const on = recording?.id === id && recording.index === index;
                      const clash = conflicts(id, key);
                      return (
                        <button
                          type="button"
                          key={key}
                          class={["keys-chip", on ? "recording" : "", clash.length ? "clash" : ""].join(" ")}
                          title={clash.length ? `${t("settings.shortcuts.conflict")}: ${clash.map(label).join(", ")}` : undefined}
                          onClick={() => setRecording(on ? null : { id, index })}
                        >
                          {on ? t("settings.shortcuts.press_keys") : keyText(key)}
                        </button>
                      );
                    })}
                    {recording?.id === id && recording.index === keys.length ? (
                      <button type="button" class="keys-chip recording" onClick={() => setRecording(null)}>
                        {t("settings.shortcuts.press_keys")}
                      </button>
                    ) : (
                      <button type="button" class="keys-add" aria-label="+" onClick={() => setRecording({ id, index: keys.length })}>
                        +
                      </button>
                    )}
                    {rebound && (
                      <button type="button" class="keys-reset" title={t("web.keys.reset")} aria-label={t("web.keys.reset")} onClick={() => resetKeys(id)}>
                        ↺
                      </button>
                    )}
                  </span>
                </div>
              );
            })}
          </section>
        );
      })}
    </>
  );
}

export const tab: SettingsTab = { id: "shortcuts", title: "settings.tab.shortcuts", order: 30, component: Shortcuts };
