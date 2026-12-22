//! Sequential rebinds. A Wayland portal can wait for user consent, so Linux
//! serializes these exchanges on a worker, never on the rendering thread.
use super::{Arc, Chord, Issue, KeyPlatform, ShortcutId, State, Weak};
use rune::{AppHandle, ChordKey, ChordMod, Shortcut, ShortcutError};

pub(super) fn accelerator(key: Chord, platform: KeyPlatform) -> Result<Shortcut, Issue> {
    use ChordMod::*;
    let mods = key.mods_on(platform);
    // Preserve Option-produced characters on macOS and AltGr elsewhere,
    // including when an old preferences file predates shortcut validation.
    let text = matches!(key.key(), ChordKey::Char(_))
        && mods.contains(&Alt)
        && if platform == KeyPlatform::Mac { !mods.contains(&Primary) && !mods.contains(&Ctrl) } else { mods.contains(&Primary) };
    if text {
        return Err(Issue::Unsafe(key));
    }
    let shortcut = Shortcut::parse_on(&key.to_string(), platform).map_err(|_| Issue::Unsafe(key))?;
    shortcut.require_modifier().map_err(|_| Issue::Unsafe(key))?;
    Ok(shortcut)
}

pub(super) struct Job {
    pub(super) ticket: Weak<()>,
    pub(super) ids: Vec<ShortcutId>,
    pub(super) keys: Option<Vec<Chord>>,
}

pub(super) struct ResultSet {
    ticket: Weak<()>,
    ids: Vec<ShortcutId>,
    issue: Option<Issue>,
}

impl Job {
    pub(super) fn run(
        self,
        mut register: impl FnMut(usize, Shortcut, Weak<()>) -> Result<ShortcutId, ShortcutError>,
        mut remove: impl FnMut(ShortcutId) -> Result<(), ShortcutError>,
    ) -> ResultSet {
        let Self { ticket, mut ids, keys } = self;
        let mut release = |ids: &mut Vec<ShortcutId>| {
            ids.retain(|&id| !matches!(remove(id), Ok(()) | Err(ShortcutError::UnknownId | ShortcutError::NotRunning)));
            if ids.is_empty() { Ok(()) } else { Err(Issue::Release) }
        };
        let install = |ids: &mut Vec<ShortcutId>| {
            let Some(keys) = keys else { return Ok(()) };
            if keys.is_empty() {
                return Err(Issue::Missing);
            }
            let shortcuts = keys.iter().map(|&key| accelerator(key, KeyPlatform::current())).collect::<Result<Vec<_>, _>>()?;
            for (index, (key, shortcut)) in keys.into_iter().zip(shortcuts).enumerate() {
                if ticket.strong_count() == 0 {
                    break;
                }
                let id = register(index, shortcut, ticket.clone()).map_err(|error| match error {
                    ShortcutError::Conflict => Issue::Conflict(key),
                    ShortcutError::InvalidAccelerator(_) => Issue::Unsafe(key),
                    ShortcutError::PermissionDenied => Issue::Permission,
                    ShortcutError::Unsupported => Issue::Unsupported,
                    _ => Issue::Registration,
                })?;
                ids.push(id);
            }
            Ok(())
        };

        let mut result = release(&mut ids);
        if result.is_ok() {
            result = install(&mut ids);
            // Never keep just some of the aliases, even after a delayed
            // denial or after the user turned the switch off mid-consent.
            if (result.is_err() || ticket.strong_count() == 0)
                && let Err(error) = release(&mut ids)
            {
                result = Err(error);
            }
        }
        ResultSet { ticket, ids, issue: result.err() }
    }

    fn execute(self, handle: &AppHandle<State>, title: &'static str) -> ResultSet {
        self.run(
            |index, key, ticket| {
                let name = format!("flowie-rune-quick-capture-{index}");
                // Windows uses RegisterHotKey with MOD_NOREPEAT. Requesting
                // release events would unnecessarily install a keyboard hook.
                #[cfg(target_os = "windows")]
                {
                    handle.register_shortcut_named(key, name, title, move |s, tx| super::request(s, tx, &ticket))
                }
                // Rune deduplicates autorepeat for phase-aware handlers until
                // the matching physical or synthesized release is delivered.
                #[cfg(not(target_os = "windows"))]
                {
                    handle.register_hold_shortcut_named(key, name, title, move |s, event, tx| {
                        if event.phase == rune::ShortcutPhase::Pressed {
                            super::request(s, tx, &ticket);
                        }
                    })
                }
            },
            |id| handle.unregister_shortcut(id),
        )
    }
}

pub(super) fn finish(s: &mut State, result: ResultSet) {
    let global = &mut s.capture_global;
    global.installing = false;
    global.ids = result.ids;
    if !Weak::ptr_eq(&result.ticket, &Arc::downgrade(&global.ticket)) {
        // The previous job still owns the previous set of ids. It must hand
        // them back before a more recent request can begin unregistering.
        start(s);
        return;
    }
    global.issue = result.issue;
    if global.issue.is_none()
        && let Some(keys) = &global.desired
    {
        global.last_good.clone_from(keys);
    }
}

pub(super) fn start(s: &mut State) {
    let global = &mut s.capture_global;
    if global.installing || global.desired.is_none() && global.ids.is_empty() {
        return;
    }
    if global.desired.as_ref().is_some_and(Vec::is_empty) && global.ids.is_empty() {
        global.issue = Some(Issue::Missing);
        return;
    }
    // Demos, scripts and temporary notebooks must never grab system keys.
    let Some(handle) = s.app_handle.clone().filter(|_| s.store.database.is_some() && !crate::storage::preview()) else {
        global.issue = Some(Issue::Unsupported);
        return;
    };
    let job = Job { ticket: Arc::downgrade(&global.ticket), ids: global.ids.clone(), keys: global.desired.clone() };
    global.installing = true;
    let title = s.tr("Flowie Quick Capture", "Flowie 快捷录入");
    #[cfg(target_os = "linux")]
    if rune::task::spawn("Flowie global shortcuts", move || {
        let result = job.execute(&handle, title);
        handle.update(move |s, _| finish(s, result));
    })
    .is_err()
    {
        s.capture_global.installing = false;
        s.capture_global.issue = Some(Issue::Registration);
    }
    #[cfg(not(target_os = "linux"))]
    finish(s, job.execute(&handle, title));
}
