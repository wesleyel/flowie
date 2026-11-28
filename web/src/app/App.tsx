// The page: top bar, starred pages, breadcrumbs, then the outline (once loaded).
import { Crumbs } from "../chrome/Crumbs";
import { Header } from "../chrome/Header";
import { Starred } from "../chrome/Starred";
import { Outline } from "../outline/Outline";
import { Settings } from "../settings/Settings";
import { UpdateToast } from "../pwa";
import { loaded } from "../state/page";
import { phase } from "../state/session";

export function App() {
  return (
    <>
      <Header />
      <Starred />
      <Crumbs />
      <Settings />
      <main id="main">{phase.value === "ready" && loaded.value ? <Outline /> : null}</main>
      <UpdateToast />
    </>
  );
}
