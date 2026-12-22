//! The remote name is a local SQLite cursor key. Keeping the complete URL
//! here would leak reverse-proxy paths into every future notebook backup.
use std::path::Path;

use flowie_core::{NodeId, store};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub(crate) struct Book {
    pub(super) blocked: bool,
    owner: Option<[u8; 32]>,
    pub(super) last: Option<String>,
}

pub(super) fn remote(server: &str) -> String {
    // Hash the exact previous cursor key. Do not reduce it to the host: two
    // zones mounted on different paths on the same host are unrelated.
    key(&format!("{server}#{}", crate::sync::ZONE))
}

fn key(legacy: &str) -> String {
    store::server_cursor_key(legacy)
}

fn legacy(value: &str) -> bool {
    value.split_once("://").is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
}

fn owner(path: &Path, actor: &str) -> Option<[u8; 32]> {
    let path = path.canonicalize().ok()?;
    let actor = actor.parse::<u64>().ok().filter(|&id| id != 0)?;
    let mut hash = Sha256::new();
    hash.update(b"flowie-rune-sync-book-v1\0");
    hash.update(actor.to_be_bytes());
    hash.update(path.as_os_str().as_encoded_bytes());
    Some(hash.finalize().into())
}

impl Book {
    pub(super) fn has_owner(&self) -> bool {
        self.owner.is_some()
    }

    /// Called under the notebook lease, before Outline loads its in-memory
    /// sync state or starts the writer. Metadata failures must not lock the
    /// user out of the editor. Fail closed for sync alone.
    pub(crate) fn prepare(path: &Path) -> Self {
        if !path.is_file() {
            return Self::default();
        }
        Self::read(path).unwrap_or_else(|| Self { blocked: true, ..Self::default() })
    }

    fn read(path: &Path) -> Option<Self> {
        let mut db = store::open(path).ok()?;
        let mut book = Self::default();
        let tx = db.transaction().ok()?;
        let mut old = std::collections::BTreeSet::new();
        {
            let mut stmt = tx.prepare("SELECT key, value FROM meta WHERE key IN ('actor.app', 'sync.remote')").ok()?;
            let mut rows = stmt.query([]).ok()?;
            while let Some(row) = rows.next().ok()? {
                let name: String = row.get(0).ok()?;
                let value: String = row.get(1).ok()?;
                if name == "actor.app" {
                    book.owner = owner(path, &value);
                } else if legacy(&value) {
                    book.last = Some(key(&value));
                    old.insert(value);
                } else if value.starts_with("rune-server-v1:") {
                    book.last = Some(value);
                }
            }
            let mut stmt = tx.prepare("SELECT remote FROM sync_state").ok()?;
            let mut rows = stmt.query([]).ok()?;
            while let Some(row) = rows.next().ok()? {
                let value: String = row.get(0).ok()?;
                if legacy(&value) {
                    old.insert(value);
                }
            }
        }
        // Rename, never upsert or reconstruct cursors. This preserves the
        // exact cursor bytes, NULL state and account. A collision rolls back
        // both tables instead of guessing which copy is more recent.
        for previous in old {
            let next = key(&previous);
            let occupied: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_state WHERE remote = ?1 UNION ALL SELECT 1 FROM meta WHERE key = 'sync.remote' AND value = ?1)",
                [&next],
                |row| row.get(0),
            ).ok()?;
            if occupied {
                return None;
            }
            tx.execute("UPDATE sync_state SET remote = ?1 WHERE remote = ?2", [&next, &previous]).ok()?;
            tx.execute("UPDATE meta SET value = ?1 WHERE key = 'sync.remote' AND value = ?2", [&next, &previous]).ok()?;
        }
        tx.commit().ok()?;
        Some(book)
    }

    /// Newly created notebooks receive an actor id from the writer on open.
    /// Only a user requesting persistence needs to look it up after a flush.
    pub(super) fn account(&mut self, path: &Path, id: NodeId) -> Option<String> {
        if self.owner.is_none() {
            let db = store::open(path).ok()?;
            let actor: String = db.query_row("SELECT value FROM meta WHERE key = 'actor.app'", [], |row| row.get(0)).ok()?;
            self.owner = owner(path, &actor);
        }
        let mut hash = Sha256::new();
        hash.update(self.owner?);
        hash.update(id.to_bytes());
        Some(format!("{:x}", hash.finalize()))
    }
}
