// A month at a time. Selecting a day opens its journal; Option-click searches that day's bullets.
import { useEffect, useState } from "preact/hooks";
import { call } from "../core/rpc";
import { t } from "../i18n";
import { openDay, search } from "../state/page";

export function Calendar({ onClose }: { onClose: () => void }) {
  const [month, setMonth] = useState(() => new Date(new Date().getFullYear(), new Date().getMonth(), 1));
  const [days, setDays] = useState<Set<number>>(new Set());
  const year = month.getFullYear();
  const monthIndex = month.getMonth();
  const firstWeekday = (new Date(year, monthIndex, 1).getDay() + 6) % 7;
  const count = new Date(year, monthIndex + 1, 0).getDate();

  useEffect(() => {
    let cancelled = false;
    const known = new Set<number>();
    Promise.all(Array.from({ length: count }, async (_, index) => {
      const date = `${year}-${String(monthIndex + 1).padStart(2, "0")}-${String(index + 1).padStart(2, "0")}`;
      if (await call("journalDay", { date })) known.add(index + 1);
    })).then(() => { if (!cancelled) setDays(known); });
    return () => { cancelled = true; };
  }, [year, monthIndex, count]);

  const pick = (day: number, list: boolean) => {
    const date = `${year}-${String(monthIndex + 1).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
    onClose();
    if (list) {
      const field = document.getElementById("search");
      if (field instanceof HTMLInputElement) field.value = `date:${date}`;
      search(`date:${date}`);
    } else void openDay(date);
  };

  return (
    <dialog open class="page-dialog calendar-dialog" aria-label={t("web.pages.calendar.title")} onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section class="page-card">
        <button class="page-close" onClick={onClose} aria-label={t("web.ui.close")}>×</button>
        <div class="calendar-heading">
          <button onClick={() => setMonth(new Date(year, monthIndex - 1, 1))} aria-label={t("web.pages.calendar.previous")}>‹</button>
          <h2>{new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" }).format(month)}</h2>
          <button onClick={() => setMonth(new Date(year, monthIndex + 1, 1))} aria-label={t("web.pages.calendar.next")}>›</button>
        </div>
        <div class="calendar-grid" role="grid">
          {Array.from({ length: 7 }, (_, i) => <span class="calendar-weekday" key={`w${i}`}>{new Intl.DateTimeFormat(undefined, { weekday: "narrow" }).format(new Date(2024, 0, i + 8))}</span>)}
          {Array.from({ length: firstWeekday }, (_, i) => <span key={`e${i}`} />)}
          {Array.from({ length: count }, (_, i) => {
            const day = i + 1;
            return <button key={day} class={days.has(day) ? "has-journal" : ""} onClick={(event) => pick(day, event.altKey)} title={eventTitle(days.has(day))}>{day}</button>;
          })}
        </div>
        <p class="calendar-hint">{t("web.pages.calendar.hint")}</p>
      </section>
    </dialog>
  );
}

function eventTitle(hasJournal: boolean): string {
  return hasJournal ? t("web.pages.calendar.open_day") : t("web.pages.calendar.new_day");
}
