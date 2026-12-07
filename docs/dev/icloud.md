# iCloud Sync Internals (CloudKit)

For maintainers: what Flowie keeps in CloudKit and how images travel. For turning iCloud sync on, see [Sync & Self-Hosting](https://flowie.org/guide/sync/#icloud-app-store-editions). The engine is `flowie-doc`'s `NativeSync`, driven by `CKSyncEngine` from `apple/FlowieKit/Sources/FlowieCloudKit` (on the Mac through `crates/flowie-cloudkit`, on iOS through `flowie-ffi`).

## Schema

Container `iCloud.flowie.spokey.cn`, the user's private database. Once deployed to Production, record types and fields can only be added.

| | |
|---|---|
| Zone | `Outline` (custom; `CKSyncEngine` creates it, and recreates it if the user deletes Flowie's iCloud data) |
| `Record` | One per Flowie record: a bullet (name: its 32-hex-digit id), its tombstone, or the synced preferences (`prefs`). Field `envelope`: encrypted String holding the `flowie-sync::wire` JSON envelope, so new record kinds need no schema change. |
| `Blob` | One per image file (name: `<sha256>.<ext>`). Fields `file` (Asset), `width`, `height` (Int64, 0 if unknown), `mime` (String). |
| Indexes | None needed: `CKSyncEngine` fetches zone changes, not queries. |
| Subscriptions | `CKSyncEngine`'s own database subscription. |

## Saving and merging

Records are saved with their last-seen system fields, so a save over a newer version fails with `serverRecordChanged` and the two versions merge field by field before the next save.

## Image files

- Each image travels as a `Blob` record, sent just before the first bullet that shows it. A `serverRecordChanged` on a `Blob` means the same file is already there.
- A fetched file is kept only if it is an image whose name matches the record's. A bullet whose image hasn't arrived shows a placeholder.
- After each fetch, files that rows show but the device lacks (`NativeSync::missing_files`) are requested by name.
- Each `Blob` sent or fetched is logged (subsystem `flowie.spokey.cn`, category `icloud`); debug builds also write `sync-debug.log` beside `icloud-sync-state.json`.
- Nothing is ever deleted from the zone, and unused files aren't collected yet.

## Deploying schema changes

The `Blob` type and its fields are created in the Development schema by the first save from a development-signed build, and must then be deployed to Production from the CloudKit Dashboard before a release build can save one.
