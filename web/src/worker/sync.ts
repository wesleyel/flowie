// Sync for the browser: moves the bodies the Rust engine asks for to and from flowie-server
// with fetch (per-node-sync.md §5.1). Saves go out as soon as there are any; one fetch waits
// on the server for new records (long polling). A failed call is tried again after a wait
// that doubles from a second up to a minute. With a server never synced with before, saves
// wait until the first fetch has caught up, as on the desktop. The image files saves show go
// up first (unless the server has them), so no device gets a bullet before its file; offline,
// they wait with the saves. `stop` ends it at once: what
// answers after that is left alone, since the outline may sync elsewhere by then.
import type { Outline } from "../../pkg/flowie_wasm.js";
import type { SyncTarget, SyncView } from "../core/protocol";
import { readImage } from "./images";

const LONG_POLL = 30;
const ZONE = "outline";

export interface SyncOptions {
  onChange: () => void;
  onStatus: (view: SyncView) => void;
}

/** A failed call, sorted for the status the page shows. */
class CallError extends Error {
  constructor(
    message: string,
    readonly reason: "network" | "token" | "server",
    readonly status?: number,
  ) {
    super(message);
  }
}

export class Sync {
  private saving = false;
  private caughtUp = false;
  private failures = 0;
  private error: CallError | undefined;
  private stopped = false;
  /** Never synced with this server: saves wait for the first fetch. */
  private holding: boolean;
  /** Records fetched so far. */
  private received = 0;
  private readonly abort = new AbortController();
  private readonly headers: Record<string, string>;
  private last: SyncView | undefined;

  constructor(
    private readonly outline: Outline,
    private readonly target: SyncTarget,
    private readonly options: SyncOptions,
  ) {
    this.headers = { Authorization: `Bearer ${target.token}` };
    this.holding = outline.cursor() == null;
    // A first sync: an untouched tutorial stays out of an outline the server already has.
    if (this.holding) this.tutorial = outline.untouched_tutorial();
  }

  /** The tutorial to leave out if the first fetch brings records. */
  private tutorial: string | undefined;

  /** Image files known to be on the server. */
  private readonly uploaded = new Set<string>();

  private blobUrl(name: string): string {
    return `${this.target.server}/v1/blobs/${encodeURIComponent(name)}`;
  }

  /** Image file `name` from the server, or null when it doesn't have it or can't be reached. */
  async fetchImage(name: string): Promise<Uint8Array | null> {
    try {
      const response = await fetch(this.blobUrl(name), { headers: this.headers, signal: this.abort.signal });
      if (!response.ok) return null;
      this.uploaded.add(name);
      return new Uint8Array(await response.arrayBuffer());
    } catch {
      return null;
    }
  }

  /** Put the image files `names` on the server unless it has them: before the saves that show them. */
  private async upload(names: string[]): Promise<void> {
    for (const name of names) {
      if (this.uploaded.has(name)) continue;
      const bytes = await readImage(name);
      // Not in this browser (it came from elsewhere): the server has it or never will.
      if (!bytes) continue;
      let there = false;
      try {
        there = (await fetch(this.blobUrl(name), { method: "HEAD", headers: this.headers, signal: this.abort.signal })).ok;
      } catch (error) {
        throw new CallError(error instanceof Error ? error.message : String(error), "network");
      }
      if (!there) await this.request(this.blobUrl(name), { method: "PUT", body: bytes.slice().buffer as ArrayBuffer });
      this.uploaded.add(name);
    }
  }

  private url(path: string): string {
    return `${this.target.server}/v1/zones/${ZONE}/${path}`;
  }

  start(): void {
    this.report();
    void this.fetchLoop();
    void this.push();
  }

  stop(): void {
    this.stopped = true;
    this.abort.abort();
  }

  /** A fetch to the server, its failures sorted. */
  private async request(url: string, init: RequestInit = {}): Promise<string> {
    let response: Response;
    try {
      response = await fetch(url, { ...init, headers: { ...this.headers, ...init.headers }, signal: this.abort.signal });
    } catch (error) {
      throw new CallError(error instanceof Error ? error.message : String(error), "network");
    }
    const body = await response.text();
    if (!response.ok) {
      const reason = response.status === 401 || response.status === 403 ? "token" : "server";
      throw new CallError(`the server answered ${response.status}${body ? `: ${body}` : ""}`, reason, response.status);
    }
    return body;
  }

  private async backoff(): Promise<void> {
    const wait = Math.min(1000 * 2 ** Math.max(this.failures - 1, 0), 60000);
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, this.failures ? wait : 0);
      this.abort.signal.addEventListener("abort", () => {
        clearTimeout(timer);
        resolve();
      });
    });
  }

  private fail(error: unknown): void {
    this.failures += 1;
    this.error = error instanceof CallError ? error : new CallError(String(error), "server");
    this.report();
  }

  private succeed(): void {
    this.failures = 0;
    this.error = undefined;
  }

  /** Send what waits; call after each edit. */
  async push(): Promise<void> {
    if (this.saving || this.stopped || this.holding) return;
    this.saving = true;
    try {
      let body: string | undefined;
      while (!this.stopped && (body = this.outline.next_saves(200))) {
        this.report();
        try {
          await this.upload(this.outline.save_images(body));
          const answer = await this.request(this.url("modify"), {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body,
          });
          if (this.stopped) return;
          this.outline.on_saved(answer);
          this.succeed();
        } catch (error) {
          if (this.stopped) return;
          this.outline.on_save_failed(body, String(error));
          this.fail(error);
          await this.backoff();
        }
      }
    } finally {
      this.saving = false;
    }
    this.report();
  }

  private async fetchLoop(): Promise<void> {
    while (!this.stopped) {
      const params = new URLSearchParams({ limit: "500", wait: this.caughtUp ? String(LONG_POLL) : "0" });
      const cursor = this.outline.cursor();
      if (cursor) params.set("since", cursor);
      try {
        const body = await this.request(`${this.url("changes")}?${params}`);
        if (this.stopped) return;
        const batch = JSON.parse(body) as { more: boolean; records: unknown[] };
        this.caughtUp = !batch.more;
        this.received += batch.records?.length ?? 0;
        let changed = this.outline.on_fetched(body);
        if (this.caughtUp && this.holding && this.tutorial) {
          if (this.received > 0) changed = this.outline.discard_tutorial(this.tutorial) || changed;
          this.tutorial = undefined;
        }
        if (changed) this.options.onChange();
        this.succeed();
        if (this.caughtUp) this.holding = false;
        this.report();
        // A merged record may have something newer here to send back.
        void this.push();
      } catch (error) {
        if (this.stopped) return;
        this.fail(error);
        await this.backoff();
      }
    }
  }

  private report(): void {
    if (this.stopped) return;
    let view: SyncView;
    if (this.error) view = { phase: "offline", error: this.error.message, reason: this.error.reason, status: this.error.status };
    else if (this.caughtUp && !this.holding && !this.saving && !this.outline.has_unsent()) view = { phase: "synced", at: Date.now() };
    else view = { phase: "syncing" };
    // Don't repeat a status, but do a new time of being in sync.
    if (view.phase !== "synced" && JSON.stringify(this.last) === JSON.stringify(view)) return;
    this.last = view;
    this.options.onStatus(view);
  }
}
