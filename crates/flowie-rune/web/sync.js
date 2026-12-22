// One opt-in session. URLs have already been normalized by the Rust host.
// Each request has its own timer so a stalled long poll cannot stop uploads.
export class Transport {
  #base;
  #token;
  #session = new AbortController();

  constructor(base, token) {
    this.#base = base;
    this.#token = token;
  }

  stop() {
    this.#token = "";
    this.#session.abort();
  }

  // Stopping sync also cancels retries that haven't reached fetch yet.
  delay(ms) {
    const signal = this.#session.signal;
    return new Promise((resolve, reject) => {
      if (signal.aborted) return reject(signal.reason);
      const onStop = () => {
        clearTimeout(timer);
        reject(signal.reason);
      };
      const timer = setTimeout(() => {
        signal.removeEventListener("abort", onStop);
        resolve();
      }, ms);
      signal.addEventListener("abort", onStop, { once: true });
    });
  }

  async request(method, path, body, limit) {
    const session = this.#session.signal;
    if (session.aborted) throw session.reason;
    const controller = new AbortController();
    const cancel = () => controller.abort();
    const timer = setTimeout(cancel, 90000);
    session.addEventListener("abort", cancel, { once: true });
    try {
      const headers = { Authorization: "Bearer " + this.#token };
      if (method === "POST") headers["Content-Type"] = "application/json";
      const response = await fetch(this.#base + path, {
        method, headers, body, signal: controller.signal, redirect: "error",
        credentials: "omit", cache: "no-store", referrerPolicy: "no-referrer",
      });
      if (response.status === 404 && path.startsWith("/v1/blobs/") && (method === "HEAD" || method === "GET")) {
        return null;
      }
      // Do not echo the remote body or credentials into diagnostics.
      if (!response.ok) throw new Error("Sync HTTP " + response.status);
      if (method === "HEAD" || method === "PUT") return new Uint8Array();
      if (!response.body || Number(response.headers.get("Content-Length")) > limit) {
        throw new Error("Invalid sync response size");
      }
      // Some servers use chunked transfer or compression. Enforce the limit
      // on decoded bytes before allocating Wasm memory for the result.
      const reader = response.body.getReader();
      const chunks = [];
      let size = 0;
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        size += value.byteLength;
        if (size > limit) throw new Error("Sync response too large");
        chunks.push(value);
      }
      if (controller.signal.aborted) throw controller.signal.reason;
      if (chunks.length === 1) return chunks[0];
      const data = new Uint8Array(size);
      let offset = 0;
      for (const bytes of chunks) {
        data.set(bytes, offset);
        offset += bytes.length;
      }
      return data;
    } finally {
      clearTimeout(timer);
      session.removeEventListener("abort", cancel);
      // Also release unread error bodies and incomplete streams.
      cancel();
    }
  }
}
