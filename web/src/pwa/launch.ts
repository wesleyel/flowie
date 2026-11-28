// The installed app's shortcuts (manifest.webmanifest): `?open=today` opens today's journal page,
// `?open=search` puts the caret in the search box, once the outline is open. With
// `launch_handler: focus-existing`, a shortcut used while Flowie is open focuses that window and
// arrives through `launchQueue` instead of loading the page again.
import { effect } from "@preact/signals";
import { openToday } from "../state/page";
import { phase } from "../state/session";

interface LaunchParams {
  readonly targetURL?: string;
}

declare global {
  interface Window {
    launchQueue?: { setConsumer(consumer: (params: LaunchParams) => void): void };
  }
}

/** Run `action` once the outline is open. */
function whenReady(action: () => void): void {
  let done = false;
  const stop = effect(() => {
    if (done || phase.value !== "ready") return;
    done = true;
    // Outside the effect, so what `action` reads isn't tracked; then stop watching.
    queueMicrotask(() => {
      stop();
      action();
    });
  });
}

function open(what: string | null): void {
  if (what === "today") whenReady(() => void openToday());
  else if (what === "search") whenReady(() => document.getElementById("search")?.focus());
}

export function handleLaunch(): void {
  const url = new URL(location.href);
  const first = url.searchParams.get("open");
  if (first !== null) {
    // Off the address, so reloading doesn't do it again.
    url.searchParams.delete("open");
    history.replaceState(history.state, "", url.href);
    open(first);
  }
  let initial = first !== null;
  window.launchQueue?.setConsumer(({ targetURL }) => {
    if (!targetURL) return;
    const what = new URL(targetURL).searchParams.get("open");
    // The launch that loaded this page is handled above already.
    if (initial && what === first) {
      initial = false;
      return;
    }
    initial = false;
    open(what);
  });
}
