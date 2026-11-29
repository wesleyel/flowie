// Flowie's website and repository, and the repository's star count from GitHub's API: asked
// at most every six hours and kept per browser, so the count shows offline too; when GitHub
// can't be reached and nothing is kept, only the link shows.
import { signal } from "@preact/signals";

export const WEBSITE = "https://wesleyel.github.io/flowie/";
export const REPOSITORY = "https://github.com/wesleyel/flowie";
const API = "https://api.github.com/repos/wesleyel/flowie";
const STORAGE = "flowie.stars";
const FRESH = 6 * 60 * 60 * 1000;

interface Kept {
  stars: number;
  at: number;
}

function kept(): Kept | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(STORAGE) ?? "null") as Kept | null;
    return value && typeof value.stars === "number" && typeof value.at === "number" ? value : undefined;
  } catch {
    return undefined;
  }
}

/** The repository's stars, once known. */
export const stars = signal<number | undefined>(kept()?.stars);

let asked = false;

/** Ask GitHub for the count unless it was asked lately. */
export function loadStars(): void {
  if (asked || (kept()?.at ?? 0) > Date.now() - FRESH) return;
  asked = true;
  fetch(API, { headers: { Accept: "application/vnd.github+json" } })
    .then((response) => (response.ok ? response.json() : Promise.reject(new Error(String(response.status)))))
    .then((repo: { stargazers_count?: number }) => {
      if (typeof repo.stargazers_count !== "number") return;
      stars.value = repo.stargazers_count;
      try {
        localStorage.setItem(STORAGE, JSON.stringify({ stars: repo.stargazers_count, at: Date.now() }));
      } catch {
        // Storage blocked: shown until the page closes.
      }
    })
    .catch(() => {
      // Offline or limited: the kept count (or just the link) stays.
    });
}

/** "1.2k" for 1234, as GitHub writes counts. */
export function starText(count: number): string {
  return count >= 1000 ? `${(count / 1000).toFixed(count >= 10000 ? 0 : 1).replace(/\.0$/, "")}k` : String(count);
}
