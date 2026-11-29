use std::cell::Cell;
use std::sync::Arc;

use gpui::{AsyncApp, WeakEntity};
use http_client::http::Request;
use http_client::{AsyncBody, HttpClient};

use crate::outline::Outline;

thread_local! {
    static GITHUB_STARS: Cell<Option<u64>> = const { Cell::new(None) };
}

const GITHUB_API_URL: &str = "https://api.github.com/repos/wesleyel/flowie";
const STARS_STORAGE_KEY: &str = "flowie.stars";
const STARS_FRESH_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptStars {
    stars: u64,
    at: f64,
}

fn read_kept_stars() -> Option<KeptStars> {
    let storage = web_sys::window()?.local_storage().ok().flatten()?;
    let raw = storage.get_item(STARS_STORAGE_KEY).ok().flatten()?;
    serde_json::from_str::<KeptStars>(&raw).ok()
}

/// Formatted GitHub star count (`"1.2k"` or `"123"`), if loaded or cached in `localStorage`.
pub fn github_stars_text() -> Option<String> {
    let count = GITHUB_STARS.with(|cell| {
        if cell.get().is_none() {
            if let Some(kept) = read_kept_stars() {
                cell.set(Some(kept.stars));
            }
        }
        cell.get()
    })?;
    if count >= 10_000 {
        Some(format!("{}k", (count as f64 / 1000.0).round() as u64))
    } else if count >= 1000 {
        let s = format!("{:.1}", count as f64 / 1000.0);
        Some(format!("{}k", s.strip_suffix(".0").unwrap_or(&s)))
    } else {
        Some(count.to_string())
    }
}

pub fn start_fetch(outline: WeakEntity<Outline>, mut cx: AsyncApp, http: Arc<dyn HttpClient>) {
    let now = js_sys::Date::now();
    if let Some(kept) = read_kept_stars() {
        GITHUB_STARS.with(|cell| cell.set(Some(kept.stars)));
        if kept.at > now - STARS_FRESH_MS {
            return;
        }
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
        #[derive(serde::Deserialize)]
        struct Repo {
            stargazers_count: Option<u64>,
        }
        let Ok(repo) = serde_json::from_slice::<Repo>(&bytes) else { return };
        let Some(stars) = repo.stargazers_count else { return };
        GITHUB_STARS.with(|cell| cell.set(Some(stars)));
        if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            if let Ok(json) = serde_json::to_string(&KeptStars { stars, at: js_sys::Date::now() }) {
                let _ = storage.set_item(STARS_STORAGE_KEY, &json);
            }
        }
        let _ = outline.update(&mut cx, |_, cx| cx.notify());
    });
}
