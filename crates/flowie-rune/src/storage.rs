//! Storage belongs to the same document engine on each host. UI preferences are device-local.
use crate::Prefs;
use flowie_doc::api::Outline;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn desktop_db(get: impl FnOnce(&str) -> Option<std::ffi::OsString>, local: Option<PathBuf>) -> Result<PathBuf, String> {
    // A terminal opened by the GPUI launcher already sets FLOWIE_DB. It
    // must never opt Rune into that notebook, even while GPUI is closed.
    match get("FLOWIE_RUNE_DB").filter(|s| !s.is_empty()) {
        Some(path) => Ok(PathBuf::from(path)),
        None => Ok(local.ok_or("No application data directory")?.join("Flowie Rune").join("flowie.sqlite")),
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub(crate) fn desktop_path() -> Result<PathBuf, String> {
    desktop_db(|key| std::env::var_os(key), dirs::data_local_dir())
}

#[cfg(not(target_arch = "wasm32"))]
fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut path = db.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

#[cfg(not(target_arch = "wasm32"))]
fn preferences(db: &Path) -> PathBuf {
    // Keep the standard notebook's path. Never inherit an ambiguous
    // legacy grant for a different file that only shares its stem.
    if db.extension().is_some_and(|ext| ext == "sqlite" || cfg!(windows) && ext.eq_ignore_ascii_case("sqlite")) {
        db.with_extension("rune.json")
    } else {
        sidecar(db, ".flowie-rune.json")
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn lease(db: &Path) -> Result<(fs::File, fs::File), String> {
    let open = |path: PathBuf| {
        fs::File::options().read(true).write(true).create(true).truncate(false).open(path).map_err(|e| format!("{} ({e})", db.display()))
    };
    // Older versions lock the shared stem exclusively. Retain a read lock
    // there so an old writer cannot enter while two distinct files are open.
    let legacy = open(db.with_extension("rune.lock"))?;
    legacy.try_lock_shared().map_err(|e| format!("{} ({e})", db.display()))?;
    let current = open(sidecar(db, ".flowie-rune.lock"))?;
    current.try_lock().map_err(|e| format!("{} ({e})", db.display()))?;
    Ok((legacy, current))
}

#[derive(Default)]
pub(crate) struct Storage {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) database: Option<PathBuf>,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) sync_book: crate::sync::Book,
    #[cfg(not(target_arch = "wasm32"))]
    preferences: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    _lease: Option<(fs::File, fs::File)>,
    #[cfg(target_arch = "wasm32")]
    browser: bool,
}
impl Storage {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open() -> Result<(Self, Outline), String> {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let db = crate::mobile::data_dir()?.join("flowie.sqlite");
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let db = desktop_path()?;
        Self::at(&db)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn at(db: &Path) -> Result<(Self, Outline), String> {
        if let Some(parent) = db.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Do not start a second, stale in-memory writer on the same notebook.
        let lease = lease(db)?;
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let sync_book = crate::sync::Book::prepare(db);
        let doc = Outline::open(db).map_err(|e| e.to_string())?;
        Ok((
            Self {
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                database: Some(db.to_owned()),
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                sync_book,
                preferences: Some(preferences(db)),
                _lease: Some(lease),
            },
            doc,
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn open() -> Result<(Self, Outline), String> {
        Ok((Self { browser: true }, crate::web::open()?))
    }

    pub fn prefs(&self) -> Prefs {
        #[cfg(not(target_arch = "wasm32"))]
        let json = self.preferences.as_ref().and_then(|p| fs::read_to_string(p).ok());
        #[cfg(target_arch = "wasm32")]
        let json = if self.browser { crate::web::load_prefs() } else { None };
        let mut prefs: Prefs = json.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        prefs.font_size = prefs.font_size.clamp(14., 22.);
        prefs.accent = prefs.accent.min(crate::styles::ACCENTS.len() - 1);
        prefs.recent.truncate(12);
        prefs
    }

    pub fn save_prefs(&self, prefs: &Prefs) -> Result<(), String> {
        let json = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
        #[cfg(target_arch = "wasm32")]
        if self.browser {
            return crate::web::save_prefs(&json);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &self.preferences
            && fs::read_to_string(path).ok().as_ref() != Some(&json)
        {
            let pending = path.with_extension("json.tmp");
            fs::write(&pending, json).map_err(|e| e.to_string())?;
            fs::rename(pending, path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn changed(&self) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        if self.browser {
            return crate::web::persist();
        }
        Ok(())
    }
}

// The document writer and sync must never see a formula that hasn't been
// accepted. The sidecar lives under the same workspace lease as the database.
#[cfg(all(not(target_arch = "wasm32"), any(target_os = "android", target_os = "ios", test)))]
impl Storage {
    fn formula_path(&self) -> Option<PathBuf> {
        self.preferences.as_ref().map(|path| path.with_extension("math.json"))
    }

    pub(crate) fn read_formula(&self) -> Result<Option<String>, String> {
        let Some(path) = self.formula_path() else { return Ok(None) };
        match fs::read_to_string(path) {
            Ok(json) => Ok(Some(json)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub(crate) fn save_formula(&self, json: Option<&str>) -> Result<(), String> {
        use std::io::{ErrorKind, Write};

        let Some(path) = self.formula_path() else { return Ok(()) };
        let Some(json) = json else {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        };
        let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut pending = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        pending.write_all(json.as_bytes()).and_then(|()| pending.as_file().sync_all()).map_err(|e| e.to_string())?;
        pending.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
impl Storage {
    const FORMULA: &str = "flowie-rune:math-draft:v1";

    pub(crate) fn read_formula(&self) -> Result<Option<String>, String> {
        if !self.browser {
            return Ok(None);
        }
        crate::web::preferences()?.get_item(Self::FORMULA).map_err(crate::web::message)
    }

    pub(crate) fn save_formula(&self, json: Option<&str>) -> Result<(), String> {
        if !self.browser {
            return Ok(());
        }
        let local = crate::web::preferences()?;
        match json {
            Some(json) => local.set_item(Self::FORMULA, json),
            None => local.remove_item(Self::FORMULA),
        }
        .map_err(crate::web::message)
    }
}

pub(crate) fn chinese() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::chinese()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let language = std::env::var("FLOWIE_LANG").ok();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let language = language.or_else(|| rune::system_languages().into_iter().next());
        language.or_else(sys_locale::get_locale).is_some_and(|l| l.to_ascii_lowercase().starts_with("zh"))
    }
}

pub(crate) fn preview() -> bool {
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
    {
        false
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    {
        // Release builds ignore Rune's tooling arguments. Never silently
        // replace a real notebook with a non-persistent editor in that case.
        if !cfg!(any(debug_assertions, feature = "capture")) {
            return false;
        }
        std::env::args_os().any(|s| {
            matches!(
                s.to_str(),
                Some("--snap" | "--tree" | "--script" | "--trace" | "--scene" | "--list-scenes" | "--html" | "--video" | "--strip")
            )
        })
    }
}

#[cfg(all(test, not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))))]
mod tests {
    use super::*;
    use crate::State;
    use rune::{CloseResponse, QuitResponse};

    #[test]
    fn desktop_ignores_inherited_gpui_database() {
        let local = PathBuf::from("local");
        let default = local.join("Flowie Rune").join("flowie.sqlite");
        let paper = |key: &str| (key == "FLOWIE_DB").then(|| "paper.sqlite".into());
        assert_eq!(desktop_db(paper, Some(local.clone())).unwrap(), default);
        assert_eq!(desktop_db(|_| Some("".into()), Some(local)).unwrap(), default);
        let rune = |key: &str| (key == "FLOWIE_RUNE_DB").then(|| "rune-dev.sqlite".into());
        assert_eq!(desktop_db(rune, None).unwrap(), PathBuf::from("rune-dev.sqlite"));
    }

    #[test]
    fn same_stem_notebooks_cannot_share_access_or_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("日记.sqlite");
        let b = dir.path().join("日记.db");
        let (store_a, _doc_a) = Storage::at(&a).unwrap();
        let mut prefs = store_a.prefs();
        prefs.agent.access = crate::agent::Access::ReadWrite;
        store_a.save_prefs(&prefs).unwrap();
        store_a.save_formula(Some("math A")).unwrap();
        assert!(a.with_extension("rune.json").is_file());
        let (store_b, _doc_b) = Storage::at(&b).unwrap();
        assert_eq!(store_b.prefs().agent.access, crate::agent::Access::Off);
        assert!(store_b.read_formula().unwrap().is_none());
        store_b.save_prefs(&store_b.prefs()).unwrap();
        store_b.save_formula(Some("math B")).unwrap();
        assert_eq!(store_a.read_formula().unwrap().as_deref(), Some("math A"));
        assert_eq!(store_a.prefs().agent.access, crate::agent::Access::ReadWrite);
        assert!(Storage::at(&a).is_err());
        assert!(Storage::at(&b).is_err());
    }

    #[test]
    fn an_older_exclusive_lease_still_protects_the_notebook() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("example.db");
        let old = fs::File::create(db.with_extension("rune.lock")).unwrap();
        old.try_lock().unwrap();
        assert!(Storage::at(&db).is_err());
        drop(old);
        let (_store, _doc) = Storage::at(&db).unwrap();
        let old = fs::File::options().write(true).open(db.with_extension("rune.lock")).unwrap();
        assert!(old.try_lock().is_err());
    }

    #[test]
    fn failed_open_can_close_without_hiding_the_reason() {
        let mut s = State::new(Storage::default(), Outline::in_memory(), false);
        s.blocked = true;
        s.error = Some("locked".into());
        assert!(matches!(s.close_request(), CloseResponse::Close));
        assert!(matches!(s.quit_request(), QuitResponse::Quit));
        s.flush();
        assert_eq!(s.error.as_deref(), Some("locked"));
    }

    #[test]
    fn failed_sqlite_write_defers_exit_until_retry_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("retry.sqlite");
        {
            let (storage, doc) = Storage::at(&db).unwrap();
            let mut s = State::new(storage, doc, false);
            s.doc.flush().unwrap();
            // Fail actual commits without changing permissions or depending on lock timeouts.
            let connection = flowie_core::store::open(&db).unwrap();
            connection
                .execute_batch(
                    "CREATE TRIGGER stop_write BEFORE INSERT ON nodes
                 BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
                )
                .unwrap();
            assert_eq!(s.doc.import_text("- keep me", None).unwrap().count, 1);
            assert!(matches!(s.close_request(), CloseResponse::Defer));
            assert!(matches!(s.quit_request(), QuitResponse::Defer));
            assert!(s.error.as_deref().is_some_and(|err| err.contains("simulated write failure")));
            connection.execute_batch("DROP TRIGGER stop_write").unwrap();
            assert!(matches!(s.quit_request(), QuitResponse::Quit));
            assert!(matches!(s.close_request(), CloseResponse::Close));
            assert!(s.error.is_none());
        }
        let (storage, doc) = Storage::at(&db).unwrap();
        let s = State::new(storage, doc, false);
        assert_eq!(s.rows.len(), 1);
        assert_eq!(s.rows[0].text, "keep me");
    }
}
