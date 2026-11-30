# Sync & Self-Hosting

Flowie stores your outline locally first and can optionally sync between devices in one of two ways, chosen in **Settings → Sync**:

- **Your own server**: every desktop build (macOS, Windows, Linux) and the browser version can sync through `flowie-server`, a small self-hosted backend (one binary over a SQLite file, available as a multi-arch Docker image on GitHub Container Registry).
- **iCloud**: supported in signed App Store editions on Mac (macOS 14+), iPhone, and iPad *(App Store editions coming soon)* through your private iCloud database.

An outline syncs with one backend at a time.

## Sync with your own server

`flowie-server` stores encrypted-in-transit envelopes without inspecting them, and every device merges changes field by field using hybrid logical clocks, so concurrent or offline edits on different devices all reconcile cleanly.

### Run with Docker (recommended)

Prebuilt multi-architecture images (`linux/amd64`, `linux/arm64`) are published to GitHub Container Registry at **`ghcr.io/wesleyel/flowie-server`**.

Using [Docker Compose](../../docker-compose.yml) (persisting the SQLite database and image blobs in the `flowie-data` volume):

```bash
docker compose up -d
```

Or run the container directly:

```bash
docker run -d \
  --name flowie-server \
  --restart unless-stopped \
  -p 127.0.0.1:8787:8787 \
  -v flowie-data:/data \
  ghcr.io/wesleyel/flowie-server:latest
```

Issue a device token (shown only once):

```bash
docker compose exec flowie-server flowie-server token add laptop
# or with docker run:
# docker exec flowie-server flowie-server token add laptop
```

`docker-compose.yml` binds `127.0.0.1:8787` so you can place Caddy, nginx, or Traefik in front of it for TLS, and also includes a commented example for serving `web/dist` directly (or building from local source instead of pulling from GHCR).

### Run from source

Build `flowie-server` from this repository (see [Building from Source](../dev/building.md) for the Rust toolchain):

```bash
cargo build --release -p flowie-server
```

Issue a token for each device, and keep it (shown only once):

```bash
./target/release/flowie-server token add laptop
```

Then serve:

```bash
./target/release/flowie-server serve --listen 127.0.0.1:8787
```

| Option | Default | Description |
|---|---|---|
| `--db PATH` | `flowie-server.sqlite` | SQLite database for sync records and device tokens |
| `--blobs DIR` | `blobs` | Directory for image files |
| `--listen ADDR` | `127.0.0.1:8787` | Socket address to bind |
| `--web DIR` | *(none)* | Optional directory containing `web/dist` to serve the browser app |

`flowie-server token list` shows issued devices, and `flowie-server token revoke NAME` locks one out. The server speaks plain HTTP: put it behind a reverse proxy that terminates TLS (Caddy, nginx), and configure devices with the `https://` address. Every token can read and write the whole outline, so issue them only to your own devices.

### In a browser (preview)

Flowie's browser version runs locally first, with sync optional:

- **Hosted preview**: open <https://wesleyel.github.io/flowie/app/>. Your outline is kept in your browser's origin private file system (OPFS), with no server or token needed; turn sync on later in **Settings → Sync** with your server's `https://` address and a device token.
- **Any HTTPS static host**: build `web/dist` with `scripts/build-web.sh` and serve that folder at any root or subpath (`base: "./"`). **HTTPS** (or `localhost` / `127.0.0.1`) is required: browsers expose OPFS and service workers only in a secure context. `flowie-server` answers CORS requests on `/v1/*` (`Authorization: Bearer` tokens, no cookies), so a static site on another domain can sync with your server.
- **Served by `flowie-server`**:

```bash
scripts/build-web.sh
./target/release/flowie-server serve --web web/dist
```

Opening the server's address pre-fills that server when you turn sync on in **Settings → Sync**.

A service worker caches the app's own files (fixing `.wasm` MIME types if a static host mislabels them), so Flowie opens offline and can be installed as an app. When a new build is deployed, the service worker installs it in the background so it is ready on the next visit instead of reloading while you type.

**Browser compatibility and storage**:
- SQLite runs over OPFS synchronous access handles (`sahpool` in a dedicated Web Worker), supported in Chromium 108+, Firefox 111+, and Safari 16.4+.
- Flowie requests persistent storage (`navigator.storage.persist()`) on startup and shows the current storage mode in **Settings → General**. If the browser keeps storage as best-effort (or in Safari, when an uninstalled site isn't opened for 7 days), export a `.flowie` or OPML backup from time to time, or install Flowie as an app / turn on sync.
- Where OPFS isn't available (such as Safari Private Browsing or older browsers), Flowie falls back to an in-memory outline for that tab and notes it on the status indicator and in Settings.

### Turn it on in Flowie

In **Settings → Sync**, choose **My own server**, enter the server's address and the device's token. The icon in the top bar shows whether sync is up to date, syncing or offline (click it for details). Edits made while the server can't be reached are kept and sent later.

- Before the first sync with a server (or iCloud), Flowie copies the database beside itself as `flowie.sqlite.before-sync-<time>`.
- A server (or iCloud) this outline didn't sync with last gets all of it, bullets written before sync was turned on included.
- A new device joining an outline that is already on the server leaves out its own tutorial if you haven't touched it.
- The bullet you are typing in takes what changed on other devices when you leave it.
- When two devices change the same text at the same time, the version that loses is listed under **Conflict copies** in Settings → Sync, to restore as a bullet or dismiss.
- **Start over from the server** replaces this device's outline with the server's instead of merging them; the old one is kept beside the database as `flowie.sqlite.replaced-<time>` (with its images), which Flowie can open.
- Collapsed bullets, the page you are on and scroll positions stay per device.

## iCloud (App Store editions, coming soon)

On the Mac, choose **iCloud** in Settings → Sync; the iPhone and iPad app syncs through iCloud by itself. Both require the device to be signed in to iCloud (System Settings → Apple Account on the Mac, Settings on iPhone/iPad) and sync through that account's private iCloud database with encrypted fields, so only you can read it.

Only builds signed for Flowie's iCloud container (`iCloud.flowie.spokey.cn`) can use iCloud: the Mac App Store / TestFlight and iOS App Store builds *(coming soon)*. A build from source, Homebrew, or a GitHub release reports *iCloud is unavailable in this build* and can sync with your own server instead.

Everything in the sync list above holds for iCloud too (the snapshot before the first sync, the tutorial, the bullet you are typing in, conflict copies), except Start over, which is only for a server. Signing out of iCloud stops sync and keeps the outline on the device; signing in to another account sends the whole outline to that account.

### CloudKit schema

What Flowie keeps in CloudKit, in the container `iCloud.flowie.spokey.cn` (deployed to Production once from the CloudKit Dashboard; after that, record types and fields can only be added):

| | |
|---|---|
| Database | the user's private database |
| Zone | `Outline` (a custom zone; `CKSyncEngine` creates it, and makes it again if the user deletes Flowie's iCloud data) |
| Record type | `Record`, one per Flowie record: a bullet (record name: its id, 32 hex digits), its tombstone once deleted for good, and the synced preferences (record name `prefs`) |
| Field | `envelope`: String, encrypted (`encryptedValues`). The record as JSON (the envelope in `flowie-sync::wire`: version, kind, id, payload); each record's kind is inside it, so new kinds need no schema change |
| Record type | `Blob`, one per image file (record name: `flowie_sync::blob_name`, today the file's own name, `<sha256>.<ext>`) |
| Fields | `file`: Asset (a `CKAsset`; assets can't be encrypted fields, CloudKit encrypts them at rest anyway); `width`, `height`: Int(64), the size in pixels (0 when not known); `mime`: String. All plain fields, none indexed |
| Indexes | none needed: `CKSyncEngine` fetches by zone changes, not by query. (`recordName` queryable only helps browsing records in the Dashboard; encrypted fields can't be indexed) |
| Subscriptions | `CKSyncEngine`'s own database subscription (silent pushes) |

Records are saved with their last-seen system fields, so a save over a newer version fails with `serverRecordChanged` and the two versions merge field by field before the next save.

Image files travel as `Blob` records. The engine (`NativeSync::next_saves`) puts a bullet's file just before the bullet the first time it is sent, unless it knows the file is in iCloud already; a `Blob` is always saved as a new record, so `serverRecordChanged` on one means the same file is there (its name is its contents). A fetched file is kept only if it is an image whose name matches the record's, and noted with its size; a bullet whose file comes later shows a placeholder (on iOS: *Image not downloaded from iCloud yet*) until it does. After each fetch, the files that rows show but this device doesn't have (`NativeSync::missing_files`) are asked for by name, each once while the engine runs (again if iCloud had it but sent no file): a `Blob` that came without its download is behind `CKSyncEngine`'s place in the zone and wouldn't come again otherwise. Each `Blob` fetched or sent is logged (subsystem `flowie.spokey.cn`, category `icloud`) with what became of it; debug builds also write those lines to `sync-debug.log` beside `icloud-sync-state.json` (256 KB, then `sync-debug.old.log`). Nothing is ever deleted from the zone: Flowie ignores every record deletion it fetches, and unused files aren't collected yet. Versions before `Blob` ignore those records.

The `Blob` type and its fields are created in the Development schema by the first save from a development-signed build, and must then be deployed to Production from the CloudKit Dashboard before a release build can save one.
