// Run with node --test crates/flowie-rune/web/storage.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { openStorage } from "./storage.js";

const first = "a".repeat(64) + ".png";
const second = "b".repeat(64) + ".jpg";

function save(store, images) {
  const batch = store.imageBatch();
  for (const [name, bytes] of images) batch.put(name, bytes);
  return batch.done();
}

// Drive transaction completion independently of individual requests.
function workspace(t) {
  const original = Uint8Array.of(1, 2, 3);
  const data = new Map([["current", { revision: 7, bytes: original }]]);
  const pending = [];
  const db = {
    transaction(name, mode, options) {
      assert.equal(name, "snapshots");
      const staged = new Map();
      const tx = {
        objectStore() {
          return {
            get(key) {
              queueMicrotask(() => tx.oncomplete());
              return { result: structuredClone(data.get(key)) };
            },
            put(bytes, key) {
              staged.set(key, structuredClone(bytes));
              return { result: key };
            },
          };
        },
        complete() {
          for (const [key, bytes] of staged) data.set(key, bytes);
          tx.oncomplete();
        },
        abort() {
          tx.aborted = true;
          tx.onabort();
        },
      };
      if (mode === "readwrite") {
        assert.equal(options.durability, "strict");
        pending.push(tx);
      }
      return tx;
    },
  };
  const host = {
    open(name, version) {
      assert.equal(name, "flowie-rune");
      assert.equal(version, 1, "existing workspaces must open without migration");
      const request = { result: db };
      queueMicrotask(() => request.onsuccess());
      return request;
    },
  };
  const window = { addEventListener() {}, removeEventListener() {} };
  const localStorage = { getItem: () => null, removeItem() {} };
  for (const [key, value] of Object.entries({ indexedDB: host, localStorage, window })) {
    const old = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => {
      if (old) Object.defineProperty(globalThis, key, old);
      else delete globalThis[key];
    });
  }
  return { data, pending, original };
}

test("images survive reopening without changing the v1 notebook", async t => {
  const { pending, original } = workspace(t);
  const store = await openStorage();
  assert.deepEqual(store.takeDatabase(), original);
  const png = Uint8Array.of(77, 1, 2, 88).subarray(1, 3);
  let done = false;
  const saving = save(store, [[first, png]]).then(() => { done = true; });
  await Promise.resolve();
  assert.equal(done, false);
  png.fill(9);
  pending.shift().complete();
  await saving;
  const reopened = await openStorage();
  assert.deepEqual(reopened.takeDatabase(), original);
  const image = await reopened.readImage(first);
  assert.deepEqual(image, Uint8Array.of(1, 2));
  assert.equal(image.buffer.byteLength, 2, "must not persist unrelated bytes outside a Wasm view");
  assert.equal(await reopened.readImage(second), undefined);
});

test("a subsequent SQLite snapshot keeps attachments available", async t => {
  const { pending } = workspace(t);
  const store = await openStorage(() => Uint8Array.of(8, 9), () => {});
  const storing = save(store, [[first, Uint8Array.of(4, 3)]]);
  pending.shift().complete();
  await storing;
  store.changed();
  store.retry();
  pending.shift().complete();
  const reopened = await openStorage();
  assert.deepEqual(reopened.takeDatabase(), Uint8Array.of(8, 9));
  assert.deepEqual(await reopened.readImage(first), Uint8Array.of(4, 3));
});

test("an aborted batch leaves existing attachments intact", async t => {
  const { data, pending } = workspace(t);
  data.set("image:" + first, Uint8Array.of(3));
  const store = await openStorage();
  const saving = save(store, [[first, Uint8Array.of(5)], [second, Uint8Array.of(6)]]);
  const tx = pending.shift();
  tx.error = new Error("quota");
  tx.abort();
  await assert.rejects(saving, /quota/);
  assert.deepEqual(await store.readImage(first), Uint8Array.of(3));
  assert.equal(await store.readImage(second), undefined);
  const retry = save(store, [[second, Uint8Array.of(6)]]);
  pending.shift().complete();
  await retry;
  assert.deepEqual(await store.readImage(second), Uint8Array.of(6));
});

test("invalid names and records cannot reach the notebook key", async t => {
  const { pending, data, original } = workspace(t);
  const store = await openStorage();
  await assert.rejects(save(store, [[first, Uint8Array.of(1)], ["current", Uint8Array.of(2)]]));
  await assert.rejects(save(store, [[first, new Uint8Array()]]));
  await assert.rejects(save(store, [[second, new Uint8Array((50 << 20) + 1)]]));
  await assert.rejects(store.readImage("../" + first));
  assert.ok(pending.every(tx => tx.aborted));
  assert.equal(data.has("image:" + first), false);
  data.set("image:" + first, { bytes: Uint8Array.of(1) });
  await assert.rejects(store.readImage(first));
  assert.deepEqual(store.takeDatabase(), original);
});
