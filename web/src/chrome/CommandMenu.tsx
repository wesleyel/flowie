// The top bar's menu, in place of the desktop's menu bar: every command the browser has, by
// group, with its keys (app/keymap.ts), and Help (the tutorial, the shortcuts, the website and
// GitHub). Choosing one runs it; Esc or a click elsewhere closes the menu.
import { useEffect, useRef, useState } from "preact/hooks";
import { COMMANDS } from "../app/commands";
import { BINDINGS, GROUPS, hint, keysFor, label } from "../app/keymap";
import { REPOSITORY, WEBSITE } from "../core/github";
import { t } from "../i18n";
import { openSettings } from "../settings/state";

export function CommandMenu() {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (!menu.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    addEventListener("mousedown", onDown);
    addEventListener("keydown", onKey);
    return () => {
      removeEventListener("mousedown", onDown);
      removeEventListener("keydown", onKey);
    };
  }, [open]);

  const run = (action: () => unknown) => {
    setOpen(false);
    void action();
  };
  const item = (key: string, text: string, action: () => unknown, keys?: string) => (
    <button type="button" role="menuitem" key={key} onClick={() => run(action)}>
      <span>{text}</span>
      {keys && <kbd>{keys}</kbd>}
    </button>
  );

  return (
    <div class="command-menu" ref={menu}>
      <button type="button" id="commands" title={t("web.menu.title")} aria-label={t("web.menu.title")} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        ☰
      </button>
      {open && (
        <div class="command-list" role="menu" aria-label={t("web.menu.title")}>
          {GROUPS.map((group) => {
            const commands = BINDINGS.filter((b) => b.web && b.group === group && b.id in COMMANDS);
            if (!commands.length) return null;
            return (
              <section key={group}>
                <h3>{t(`group.${group}`)}</h3>
                {commands.map(({ id }) => item(id, label(id), COMMANDS[id], keysFor(id).length ? hint(id) : undefined))}
              </section>
            );
          })}
          <section>
            <h3>{t("menu.help.title")}</h3>
            {item("tutorial", t("menu.help.tutorial"), () => window.dispatchEvent(new CustomEvent("flowie:tutorial")))}
            {item("shortcuts", t("settings.shortcuts.title"), () => openSettings("shortcuts"))}
            {item("website", t("web.about.website"), () => window.open(WEBSITE, "_blank", "noopener"))}
            {item("github", "GitHub", () => window.open(REPOSITORY, "_blank", "noopener"))}
          </section>
        </div>
      )}
    </div>
  );
}
