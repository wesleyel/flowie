# AI Assistants (MCP)

Flowie includes a built-in [Model Context Protocol (MCP)](https://modelcontextprotocol.io) server so AI agents can read and edit your outline. Allow it in **Settings → Agent** (`Off` / `Read only` / `Read & write`; default `Read only`), then register it — for example with Claude Code:

```bash
claude mcp add flowie -- /Applications/Flowie.app/Contents/MacOS/Flowie mcp
```

`flowie mcp` speaks MCP over stdio and forwards to the running app through an owner-only Unix socket (or named pipe on Windows), starting Flowie in the background if needed. Edits go through the app, so they appear live, are saved normally, briefly highlight the changed bullets, optionally focus the edited location (**Settings → Agent → Focus edited bullets**), and each tool call is one `⌘Z` undo step; deletions go to the Trash. To change many bullets at once, `batch` applies a list of `create` / `journal` / `update` / `complete` / `move` / `delete` ops all or nothing, as one undo step; a `create` op can carry a `key` that later ops use as `"$key"` to refer to the bullet it created.

## Tools

- `current` — the page, active search filter, and focused or selected bullet(s) currently open in Flowie
- `search` — search bullets using Flowie's [search syntax](usage.md#search)
- `read` — read Markdown with a short id like `[id:3f9a1c]` per bullet (tools accept any unique prefix of 4 or more hex digits, as git does for commits, plus `"home"`, `"current"`, `"today"` or a `YYYY-MM-DD` date); supports `ids` for several bullets in one call
- `starred` — list starred pages
- `create` — insert Markdown list items under a parent or after a bullet
- `update` — edit bullet text, note, or type
- `complete` — toggle completion on bullets
- `move` — move one or more bullets (`ids`)
- `delete` — move bullets to Trash
- `attach_image` — attach an image to a bullet
- `journal` — read or write to a journal day
- `batch` — apply multiple operations atomically as one undo step
- `open` — navigate Flowie to a bullet or page

For a copy built from source, use the path of your bundle, e.g. `build/Flowie.app/Contents/MacOS/Flowie mcp` (or `./target/release/flowie mcp` on Linux / `flowie.exe mcp` on Windows). Sandboxed App Store builds started from a terminal still find their container and talk to the running app.

## Stability and deprecation

Tool names, required parameters, and response shapes stay backward-compatible across minor releases within a major version; new tools and optional parameters may be added in minor releases. When a tool or parameter needs to be retired or replaced, it is first marked **Deprecated** (in its tool description and in this document, noting the replacement) and removed no earlier than the next minor release. See [Versioning & Compatibility](../dev/versioning.md).
