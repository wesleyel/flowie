//! Security-scoped folder bookmarks for sandboxed macOS builds. The App Store build may
//! read a user-picked folder only while the open panel's grant lasts, so it keeps a
//! security-scoped bookmark and opens a [`Scope`] around reads.

use std::path::Path;

/// What to save after the user picks `folder` in an open panel: a bookmark to reopen it
/// later, empty where none is needed or macOS wouldn't make one (outside the sandbox).
pub fn bookmark(folder: &Path) -> Vec<u8> {
    #[cfg(target_os = "macos")]
    {
        mac::bookmark(folder).unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = folder;
        Vec::new()
    }
}

/// Access grant to a bookmarked folder from [`Scope::open`] until drop.
///
/// Without a bookmark (or outside macOS) it does nothing, and plain filesystem access decides.
pub struct Scope {
    #[cfg(target_os = "macos")]
    _inner: mac::Scope,
}

impl Scope {
    pub fn open(bookmark: &[u8]) -> Self {
        #[cfg(target_os = "macos")]
        {
            Self { _inner: mac::Scope::open(bookmark) }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = bookmark;
            Self {}
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSData, NSString, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions, NSURL};

    pub fn bookmark(folder: &Path) -> Option<Vec<u8>> {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(folder.to_str()?), true);
        let options = NSURLBookmarkCreationOptions::WithSecurityScope | NSURLBookmarkCreationOptions::SecurityScopeAllowOnlyReadAccess;
        let data = url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(options, None, None).ok()?;
        Some(data.to_vec())
    }

    pub struct Scope(Option<Retained<NSURL>>);

    impl Scope {
        pub fn open(bookmark: &[u8]) -> Self {
            if bookmark.is_empty() {
                return Self(None);
            }
            let data = NSData::with_bytes(bookmark);
            let mut stale = Bool::NO;
            // SAFETY: `stale` is a valid pointer for the call.
            let url = unsafe {
                NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
                    &data,
                    NSURLBookmarkResolutionOptions::WithSecurityScope | NSURLBookmarkResolutionOptions::WithoutUI,
                    None,
                    &mut stale,
                )
            };
            // SAFETY: balanced by `stopAccessingSecurityScopedResource` in `drop`.
            Self(url.ok().filter(|url| unsafe { url.startAccessingSecurityScopedResource() }))
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            if let Some(url) = &self.0 {
                // SAFETY: only reached after a successful `startAccessingSecurityScopedResource`.
                unsafe { url.stopAccessingSecurityScopedResource() };
            }
        }
    }
}
