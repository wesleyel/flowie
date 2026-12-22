// node --test crates/flowie-rune/web/sync.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { Transport } from "./sync.js";

const base = "https://example.invalid/notes";
const path = "/v1/zones/outline/modify";

test("sends only the device authorization and returns owned response bytes", async t => {
  const transport = new Transport(base, "sample");
  t.mock.method(globalThis, "fetch", async (url, init) => {
    assert.equal(url, base + path);
    assert.equal(init.method, "POST");
    assert.equal(init.redirect, "error");
    assert.equal(init.credentials, "omit");
    assert.equal(init.cache, "no-store");
    assert.equal(init.referrerPolicy, "no-referrer");
    assert.deepEqual(init.headers, { Authorization: "Bearer sample", "Content-Type": "application/json" });
    assert.deepEqual(init.body, Uint8Array.of(1, 2));
    return new Response(Uint8Array.of(3, 4));
  });
  assert.deepEqual(await transport.request("POST", path, Uint8Array.of(1, 2), 2), Uint8Array.of(3, 4));
});

test("missing blobs, rejected changes and oversized streams are distinct", async t => {
  const transport = new Transport(base, "sample");
  const answer = t.mock.method(globalThis, "fetch", async () => new Response("private", { status: 404 }));
  assert.equal(await transport.request("HEAD", "/v1/blobs/image", null, 4), null);
  assert.equal(await transport.request("GET", "/v1/blobs/image", null, 4), null);
  await assert.rejects(transport.request("GET", path, null, 20), { message: "Sync HTTP 404" });
  await assert.rejects(transport.request("PUT", "/v1/blobs/image", Uint8Array.of(1), 4), /HTTP 404/);
  answer.mock.mockImplementation(async () => new Response("ok", { headers: { "Content-Length": "200" } }));
  await assert.rejects(transport.request("GET", path, null, 10), /size/);
  answer.mock.mockImplementation(async () => new Response(new ReadableStream({
    start(controller) {
      controller.enqueue(Uint8Array.of(1, 2));
      controller.enqueue(Uint8Array.of(3, 4));
      controller.close();
    },
  })));
  await assert.rejects(transport.request("GET", path, null, 3), /large/);
  assert.deepEqual(await transport.request("GET", path, null, 4), Uint8Array.of(1, 2, 3, 4));
});

test("stop interrupts a pull, an upload and scheduled retries and prevents new requests", async t => {
  const transport = new Transport(base, "sample");
  const calls = t.mock.method(globalThis, "fetch", (_, { signal }) => new Promise((resolve, reject) => {
    signal.addEventListener("abort", () => reject(signal.reason), { once: true });
  }));
  await transport.delay(0);
  const pending = [
    transport.request("GET", "/v1/zones/outline/changes", null, 20),
    transport.request("POST", path, new Uint8Array(), 20),
    transport.delay(60000),
  ];
  transport.stop();
  transport.stop();
  pending.push(transport.request("GET", path, null, 20), transport.delay(10));
  for (const p of pending) await assert.rejects(p, { name: "AbortError" });
  assert.equal(calls.mock.callCount(), 2);
});
