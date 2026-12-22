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

#[derive(Default)]
pub(crate) struct Storage {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) database: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    preferences: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    _lease: Option<fs::File>,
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
        let lease = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(db.with_extension("rune.lock"))
            .map_err(|e| e.to_string())?;
        lease.try_lock().map_err(|e| format!("{} ({e})", db.display()))?;
        let doc = Outline::open(db).map_err(|e| e.to_string())?;
        Ok((
            Self {
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                database: Some(db.to_owned()),
                preferences: Some(db.with_extension("rune.json")),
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
