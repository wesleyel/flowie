# Sync & Self-Hosting

Your outline is always stored locally. To sync devices, pick one backend in **Settings → Sync**:

- **My own server**: `flowie-server`, for every desktop build and the browser version.
- **iCloud**: App Store editions only *(coming soon)*.

## Sync with your own server

`flowie-server` stores records without reading them; each device merges changes field by field, so offline and simultaneous edits all come through.

### Run with Docker (recommended)

Images for `linux/amd64` and `linux/arm64` are at `ghcr.io/wesleyel/flowie-server`. With this repository's [`docker-compose.yml`](../../docker-compose.yml):

```bash
docker compose up -d
docker compose exec flowie-server flowie-server token add laptop   # one token per device, shown once
```

Or without Compose:

```bash
docker run -d --name flowie-server --restart unless-stopped \
  -p 127.0.0.1:8787:8787 -v flowie-data:/data ghcr.io/wesleyel/flowie-server:latest
docker exec flowie-server flowie-server token add laptop
```

The server speaks plain HTTP on `127.0.0.1:8787`: put a TLS reverse proxy (Caddy, nginx) in front and give devices the `https://` address. Every token can read and write the whole outline.

### Run from source

```bash
cargo build --release -p flowie-server
./target/release/flowie-server token add laptop
./target/release/flowie-server serve --listen 127.0.0.1:8787
```

Options: `--db PATH` (default `flowie-server.sqlite`), `--blobs DIR` (image files, default `blobs`), `--listen ADDR`, `--web DIR` (also serve a browser build, e.g. `web/dist`). Manage devices with `token list` and `token revoke NAME`.

### Turn it on in Flowie

In **Settings → Sync**, choose **My own server** and enter the address and the device's token. The top-bar icon shows the sync state; edits made offline are sent later.

- Before the first sync, Flowie keeps a copy of the database as `flowie.sqlite.before-sync-<time>`.
- When two devices change the same text at once, the losing version goes to **Conflict copies** in Settings → Sync.
- **Start over from the server** replaces this device's outline with the server's, keeping the old one as `flowie.sqlite.replaced-<time>`.
- Collapsed bullets, the current page and scroll position stay per device.

## In a browser (preview)

<https://wesleyel.github.io/flowie/app/> works without a server and stores the outline in the browser's private storage (OPFS). It runs offline and can be installed as an app. Turn on sync in **Settings → Sync** as above.

You can also host it yourself: build `web/dist` with `scripts/release/build-web.sh` and serve it from any HTTPS host or with `flowie-server serve --web web/dist`. Browsers may clear a site's storage (Safari does after 7 days unused unless installed), so install the app, turn on sync, or export a backup now and then. Where OPFS isn't available (such as Safari Private Browsing), the outline isn't saved: **Settings → About** shows *In memory (not saved)*.

## iCloud (App Store editions, coming soon)

On the Mac (macOS 14+), choose **iCloud** in Settings → Sync; the iPhone and iPad app uses iCloud automatically. Your outline goes to your private iCloud database with encrypted fields. Builds from source, Homebrew or GitHub releases can't use iCloud. Everything in the list above applies, except Start over. Signing out of iCloud stops sync and keeps the outline on the device.

For the CloudKit details, see [iCloud Sync Internals](../dev/icloud.md).
