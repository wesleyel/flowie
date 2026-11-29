// The page: top bar, starred pages, breadcrumbs, then the outline (once loaded).
import { Crumbs } from "../chrome/Crumbs";
import { Header } from "../chrome/Header";
import { Starred } from "../chrome/Starred";
import { Outline } from "../outline/Outline";
import { Settings } from "../settings/Settings";
import { UpdateToast } from "../pwa";
import { Toast } from "../chrome/Toast";
import { Calendar } from "../pages/Calendar";
import { Trash } from "../pages/Trash";
import { Files } from "../pages/Files";
import { useEffect, useState } from "preact/hooks";
import { loaded } from "../state/page";
import { phase } from "../state/session";

export function App() {
  const [calendar, setCalendar] = useState(false);
  const [trash, setTrash] = useState(false);
  // The Import & Export dialog, open with what to import first (chosen with ⌘⇧I) or nothing.
  const [files, setFiles] = useState<File[] | null>(null);
  useEffect(() => {
    const onCalendar = () => setCalendar(true);
    const onTrash = () => setTrash(true);
    const onFiles = (event: Event) => setFiles((event as CustomEvent<File[] | undefined>).detail ?? []);
    addEventListener("flowie:calendar", onCalendar);
    addEventListener("flowie:trash", onTrash);
    addEventListener("flowie:files", onFiles);
    return () => {
      removeEventListener("flowie:calendar", onCalendar);
      removeEventListener("flowie:trash", onTrash);
      removeEventListener("flowie:files", onFiles);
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
      {files && <Files initial={files} onClose={() => setFiles(null)} />}
      <main id="main">{phase.value === "ready" && loaded.value ? <Outline /> : null}</main>
      <UpdateToast />
      <Toast />
    </>
  );
}
