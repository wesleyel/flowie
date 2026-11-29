// A short note at the bottom of the window (an image that couldn't be added, …), gone after
// a few seconds. `toast(text)` shows one, replacing the last.
import { signal } from "@preact/signals";

const note = signal<string | undefined>(undefined);
let timer: ReturnType<typeof setTimeout> | undefined;

export function toast(text: string): void {
  note.value = text;
  clearTimeout(timer);
  timer = setTimeout(() => (note.value = undefined), 4000);
}

export function Toast() {
  if (!note.value) return null;
  return (
    <div class="pwa-toast" role="status">
      <span>{note.value}</span>
    </div>
  );
}
