//! Existing Web header count: cached data is shown even if refreshing fails.
//! All I/O stays in the browser host; the strip receives an optional label.
use std::cell::Cell;

#[cfg(target_family = "wasm")]
use http_client::{http::Request, AsyncBody, HttpClient};
#[cfg(target_family = "wasm")]
use std::sync::Arc;

#[cfg(target_family = "wasm")]
thread_local! {
    static GITHUB_STARS: Cell<Option<u64>> = const { Cell::new(None) };
}

#[cfg(target_family = "wasm")]
const GITHUB_API_URL: &str = "https://api.github.com/repos/wesleyel/flowie";
const STARS_STORAGE_KEY: &str = "flowie.stars";
const STARS_FRESH_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptStars {
    stars: u64,
    at: f64,
}

/// Prime from storage first, including an expired value. Only a fresh one
/// suppresses the request; failures never replace the last usable count.
fn prime(cell: &Cell<Option<u64>>, kept: Option<KeptStars>, now: f64) -> bool {
    let Some(kept) = kept else { return false };
    cell.set(Some(kept.stars));
    kept.at > now - STARS_FRESH_MS
}

fn accept(cell: &Cell<Option<u64>>, bytes: &[u8]) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Repo {
        stargazers_count: Option<u64>,
    }
    let stars = serde_json::from_slice::<Repo>(bytes).ok()?.stargazers_count?;
    cell.set(Some(stars));
    Some(stars)
}

fn label(count: u64) -> String {
    if count >= 10_000 {
        format!("{}k", (count as f64 / 1000.0).round() as u64)
    } else if count >= 1000 {
        let s = format!("{:.1}", count as f64 / 1000.0);
        format!("{}k", s.strip_suffix(".0").unwrap_or(&s))
    } else {
        count.to_string()
    }
}

#[cfg(target_family = "wasm")]
fn read_kept_stars() -> Option<KeptStars> {
    let storage = web_sys::window()?.local_storage().ok().flatten()?;
    let raw = storage.get_item(STARS_STORAGE_KEY).ok().flatten()?;
    serde_json::from_str::<KeptStars>(&raw).ok()
}

#[cfg(target_family = "wasm")]
pub(crate) fn github_stars_text() -> Option<String> {
    let count = GITHUB_STARS.with(|cell| {
        if cell.get().is_none() {
            if let Some(kept) = read_kept_stars() {
                cell.set(Some(kept.stars));
            }
        }
        cell.get()
    })?;
    Some(label(count))
}

#[cfg(target_family = "wasm")]
pub(super) fn start_stars_fetch(http: Arc<dyn HttpClient>, on_done: impl FnOnce() + 'static) {
    let now = js_sys::Date::now();
    if GITHUB_STARS.with(|cell| prime(cell, read_kept_stars(), now)) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        use futures::AsyncReadExt as _;
        let Ok(req) = Request::get(GITHUB_API_URL).header("Accept", "application/vnd.github+json").body(AsyncBody::empty()) else {
            return;
        };
        let Ok(resp) = http.send(req).await else { return };
        if !(200..300).contains(&resp.status().as_u16()) {
            return;
        }
        let mut bytes = Vec::new();
        if resp.into_body().read_to_end(&mut bytes).await.is_err() {
            return;
        }
        let Some(stars) = GITHUB_STARS.with(|cell| accept(cell, &bytes)) else { return };
        if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            if let Ok(json) = serde_json::to_string(&KeptStars { stars, at: js_sys::Date::now() }) {
                let _ = storage.set_item(STARS_STORAGE_KEY, &json);
            }
        }
        on_done();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_hours_expires_without_erasing_the_stale_value_on_failure() {
        let cell = Cell::new(None);
        let now = 123_456_789.;
        assert!(!prime(&cell, None, now));
        assert_eq!(cell.get(), None);
        let json = r#"{"stars":1530,"at":101856789}"#;
        assert_eq!(STARS_STORAGE_KEY, "flowie.stars");
        assert!(prime(&cell, serde_json::from_str(json).ok(), now - 1.));
        assert!(!prime(&cell, serde_json::from_str(json).ok(), now));
        assert_eq!(cell.get(), Some(1530));
        for body in ["bad", "{}", r#"{"stargazers_count":null}"#, r#"{"stargazers_count":-1}"#] {
            assert_eq!(accept(&cell, body.as_bytes()), None);
            assert_eq!(cell.get(), Some(1530));
        }
        assert_eq!(accept(&cell, br#"{"stargazers_count":0}"#), Some(0));
        assert_eq!(cell.get(), Some(0));
    }

    #[test]
    fn abbreviated_counts_keep_the_original_rounding_boundaries() {
        for (count, expected) in [(999, "999"), (1000, "1k"), (1260, "1.3k"), (10_000, "10k"), (10_500, "11k")] {
            assert_eq!(label(count), expected);
        }
    }
}
