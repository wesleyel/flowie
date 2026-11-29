// The `/` command menu: appears when `/` is typed at the start of an empty row or at the
// start of text, filtered as the user types. Covers block-type changes (once wasm gains
// set_kind) and inline format insertions. The caller owns dismissal and selection.
export type SlashCommand =
  | { type: "format"; format: string; label: string; icon: string }
  | { type: "kind"; kind: string; label: string; icon: string }
  | { type: "image"; label: string; icon: string };

export const SLASH_COMMANDS: SlashCommand[] = [
  // Block types
  { type: "kind", kind: "bullet",    label: "Bullet",      icon: "•" },
  { type: "kind", kind: "paragraph", label: "Text",        icon: "¶" },
  { type: "kind", kind: "h1",        label: "Heading 1",   icon: "H1" },
  { type: "kind", kind: "h2",        label: "Heading 2",   icon: "H2" },
  { type: "kind", kind: "h3",        label: "Heading 3",   icon: "H3" },
  { type: "kind", kind: "todo",      label: "To-do",       icon: "☐" },
  { type: "kind", kind: "numbered",  label: "Numbered",    icon: "1." },
  { type: "kind", kind: "quote",     label: "Quote",       icon: "❝" },
  { type: "kind", kind: "code",      label: "Code block",  icon: "</>" },
  { type: "image",                   label: "Image",       icon: "▣" },
  // Inline formats
  { type: "format", format: "bold",      label: "Bold",          icon: "B" },
  { type: "format", format: "italic",    label: "Italic",        icon: "I" },
  { type: "format", format: "strike",    label: "Strikethrough", icon: "S" },
  { type: "format", format: "code",      label: "Inline code",   icon: "`" },
  { type: "format", format: "highlight", label: "Highlight",     icon: "H" },
  { type: "format", format: "math",      label: "Math",          icon: "∑" },
];

interface Props {
  query: string;
  onSelect: (cmd: SlashCommand) => void;
  onDismiss: () => void;
}

export function SlashMenu({ query, onSelect, onDismiss }: Props) {
  const q = query.toLowerCase();
  const items = q ? SLASH_COMMANDS.filter((c) => c.label.toLowerCase().includes(q)) : SLASH_COMMANDS;
  if (items.length === 0) {
    // No match: dismiss so typing continues normally.
    onDismiss();
    return null;
  }
  return (
    <div class="slash-menu" role="listbox" aria-label="Commands">
      {items.map((cmd) => (
        <button
          key={cmd.type + cmd.label}
          type="button"
          role="option"
          class="slash-item"
          onMouseDown={(e) => {
            e.preventDefault(); // Keep focus in the text element.
            onSelect(cmd);
          }}
        >
          <span class="slash-icon">{cmd.icon}</span>
          <span class="slash-label">{cmd.label}</span>
        </button>
      ))}
    </div>
  );
}
