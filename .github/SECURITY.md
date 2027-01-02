# Security

## Reporting a vulnerability

Please report suspected vulnerabilities privately via
[GitHub security advisories](https://github.com/wesleyel/flowie/security/advisories/new)
or by e-mail to wesleyel@icloud.com. Don't open a public issue with exploit details
or upload a real outline or credentials.

Include the affected version, platform, installation channel, reproduction steps,
and the impact. You'll get an answer within a week.

## Supported releases

Only the latest version is supported. Stable is the recommended channel for
everyday use. Security fixes are documented in the changelog and distributed
through the applicable release channels, not just the App Store. Follow
[release and update guidance](../docs/dev/distribution.md) for your installation;
store and package-managed copies use their respective update channels.

## Data and network boundaries

Flowie is local-first, not network-free. Outlines are stored locally in SQLite
(browser storage where available); normal editing does not require a Flowie account.

| Feature | When it uses the network |
|---|---|
| Updates | Direct desktop builds automatically check release metadata by default (Settings → About); they download update assets when the user installs an update. Mac App Store builds may check Apple metadata and use the store to install. Recognized package-managed copies leave updates to their manager. |
| Sync | Desktop/web self-hosted sync is off by default and sends records and images to the configured server when enabled. On supported Apple builds, iCloud uses the user's private CloudKit database; the iOS app starts iCloud sync at launch when entitled and signed in. |
| MCP | The desktop local agent defaults to read-only. The optional HTTP listener is off by default, binds to loopback when enabled unless remote access is explicitly allowed, and requires a nonempty Bearer token for remote access. The remote MCP client code accepts only explicitly enabled endpoints; no remote endpoints are configured by default. |

Only give trusted MCP clients the permissions they need (Off, Read-only or
Read-write). The HTTP transport is plain HTTP; prefer loopback or access through a trusted,
secure tunnel. Do not expose it
directly to the public Internet. A token is not a substitute for encrypted
transport. Use HTTPS for remote self-hosted sync.

See the [sync guide](https://flowie.org/guide/sync/),
[MCP setup](https://flowie.org/guide/mcp/), and
[MCP transport design](../docs/dev/mcp.md#http-transport-streamable-http--legacy-httpsse).
