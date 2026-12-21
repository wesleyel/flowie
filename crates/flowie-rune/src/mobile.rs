//! Native Rune hosts share the same application, document and view as desktop.

use std::path::PathBuf;

use crate::State;
use rune::El;

const APP_ID: &str = "org.flowie.rune";

/// Use the sandbox's persistent storage, never the bundle, process cwd or a temporary cache.
/// RuneView records Android's Context directories before calling the registered entry.
pub(crate) fn data_dir() -> Result<PathBuf, String> {
    if let Some(dirs) = rune::dirs::AppDirs::new(APP_ID) {
        return Ok(dirs.data().to_owned());
    }
    // Android may report a writable files directory but an unavailable cache directory.
    #[cfg(target_os = "android")]
    if let Some(files) = rune::android::files_dir() {
        return Ok(files.join("data").join(APP_ID));
    }
    Err("Flowie could not find the app's persistent data directory".to_owned())
}

/// Use the same handlers exercised by the shared headless Rune runtime tests.
pub(crate) fn gestures(root: El, state: &State) -> El {
    #[cfg(target_os = "android")]
    {
        crate::touch::back::android(root, state)
    }
    #[cfg(target_os = "ios")]
    {
        crate::touch::back::ios(root, state)
    }
}

#[cfg(target_os = "android")]
fn start() {
    crate::app().run();
}

#[cfg(target_os = "android")]
rune::android_main!(start);

/// Create a +1 retained RuneView for UIKit or SwiftUI embedding. Call on the main thread.
/// The standalone application instead enters Rune's UIApplication host via the shared binary.
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
// SAFETY: this is the sole definition of this app-specific C symbol.
#[unsafe(no_mangle)]
pub extern "C" fn flowie_rune_create_view() -> *mut std::ffi::c_void {
    rune::ios::view_app(crate::app())
}
