# AI Assistants (MCP)

Flowie includes a built-in [Model Context Protocol (MCP)](https://modelcontextprotocol.io) server so AI agents can read and edit your outline. Allow it in **Settings → Agent** (`Off` / `Read only` / `Read & write`; default `Read only`), then register it — for example with Claude Code:

```bash
claude mcp add flowie -- /Applications/Flowie.app/Contents/MacOS/Flowie mcp
```

`flowie mcp` talks to the running app (starting it if needed), so edits show up live and each tool call is one `⌘Z` undo step; deleted bullets go to the Trash. **Settings → Agent → Focus edited bullets** jumps to each edit.

## Tools

- `current` — the page, active search filter, and focused or selected bullet(s) currently open in Flowie
- `search` — search bullets using Flowie's [search syntax](usage.md#search)
- `read` — read bullets as Markdown with short ids like `[id:3f9a1c]` (any unique prefix of 4+ hex digits works, as do `home`, `current`, `today` and `YYYY-MM-DD`)
- `starred` — list starred pages
- `create` — insert Markdown list items under a parent or after a bullet
- `update` — edit bullet text, note, or type
- `complete` — toggle completion on bullets
- `move` — move one or more bullets (`ids`)
- `delete` — move bullets to Trash
- `attach_image` — add an image bullet from a file (`path`) in the image folder chosen in **Settings → Agent → Image folder**; Flowie reads nothing outside that folder. **Deprecated:** the `data` parameter (base64 bytes) will be removed in a later minor release
- `journal` — read or write to a journal day
- `batch` — apply several `create` / `journal` / `update` / `complete` / `move` / `delete` ops all or nothing, as one undo step
- `open` — navigate Flowie to a bullet or page

For other builds, point to their binary: `build/Flowie.app/Contents/MacOS/Flowie mcp`, `./target/release/flowie mcp` (Linux) or `flowie.exe mcp` (Windows).

## Stability and deprecation

Tool names, required parameters and responses stay compatible within a major version. A tool or parameter being retired is first marked **Deprecated** here and in its description, and removed no earlier than the next minor release. See [Versioning](../dev/versioning.md).
