// The pieces settings tabs are built from, drawn like the desktop's (settings/appearance.rs):
// a tab's title, sections set off by a line, and fields (name, hint, control), with segmented
// controls for picking one of a few choices.
import type { ComponentChildren } from "preact";

export function PageTitle({ children }: { children: ComponentChildren }) {
  return <h2 class="settings-title">{children}</h2>;
}

/** A group of related settings, set off from the next by a line. */
export function Section({ children }: { children: ComponentChildren }) {
  return <div class="settings-section">{children}</div>;
}

/** One setting: its name, what it does, and its control. */
export function Field({ label, hint, children }: { label: string; hint?: string; children: ComponentChildren }) {
  return (
    <div class="settings-field" role="group" aria-label={label}>
      <div class="settings-label">{label}</div>
      {hint && <div class="settings-hint">{hint}</div>}
      {children}
    </div>
  );
}

/** Pick one of `options`; the chosen segment is raised. */
export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div class="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          class={option.value === value ? "on" : ""}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
