// The page: top bar, starred pages, breadcrumbs, then the outline (once loaded).
import { Crumbs } from "../chrome/Crumbs";
import { Header } from "../chrome/Header";
import { Starred } from "../chrome/Starred";
import { Outline } from "../outline/Outline";
import { Settings } from "../settings/Settings";
import { UpdateToast } from "../pwa";
import { Calendar } from "../pages/Calendar";
import { Trash } from "../pages/Trash";
import { useEffect, useState } from "preact/hooks";
import { loaded } from "../state/page";
import { phase } from "../state/session";

export function App() {
  const [calendar, setCalendar] = useState(false);
  const [trash, setTrash] = useState(false);
  useEffect(() => {
    const onCalendar = () => setCalendar(true);
    const onTrash = () => setTrash(true);
    addEventListener("flowie:calendar", onCalendar);
    addEventListener("flowie:trash", onTrash);
    return () => {
      removeEventListener("flowie:calendar", onCalendar);
      removeEventListener("flowie:trash", onTrash);
    };
  }, []);
  return (
    <>
      <Header />
      <Starred />
      <Crumbs />
      <Settings />
      {calendar && <Calendar onClose={() => setCalendar(false)} />}
      {trash && <Trash onClose={() => setTrash(false)} />}
      <main id="main">{phase.value === "ready" && loaded.value ? <Outline /> : null}</main>
      <UpdateToast />
    </>
  );
}
