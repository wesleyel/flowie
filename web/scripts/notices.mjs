// Append the licenses of the page's npm dependencies to the open-source notices that
// scripts/release/build-web.sh starts with cargo-about (the Rust crates in flowie-wasm), in the same
// layout: an 80-character rule, the license's name, who uses it, a dashed rule, its text.
// Settings → About → Open-Source Notices shows the file (public/notices.txt).
// Usage: node scripts/notices.mjs public/notices.txt
import { appendFileSync, existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2];
const here = new URL("..", import.meta.url).pathname;
const pkg = JSON.parse(readFileSync(join(here, "package.json"), "utf8"));
if (!existsSync(out)) writeFileSync(out, "Third-party software notices\n\nThis application includes the following third-party components.\n\n");

/** The package and what it depends on, once each. */
function walk(name, seen = new Map()) {
  if (seen.has(name)) return seen;
  const dir = join(here, "node_modules", name);
  if (!existsSync(join(dir, "package.json"))) return seen;
  const meta = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  seen.set(name, { dir, meta });
  for (const dep of Object.keys(meta.dependencies ?? {})) walk(dep, seen);
  return seen;
}

const all = new Map();
for (const name of Object.keys(pkg.dependencies ?? {})) walk(name, all);
const rule = "=".repeat(80);
for (const [name, { dir, meta }] of [...all].sort(([a], [b]) => a.localeCompare(b))) {
  const file = readdirSync(dir).find((f) => /^(license|licence|copying)(\.|$)/i.test(f));
  const text = file ? readFileSync(join(dir, file), "utf8").trim() : `${meta.license ?? "See the package"}`;
  appendFileSync(out, `${rule}\n${meta.license ?? "License"}\nUsed by:\n  - ${name} ${meta.version}\n${"-".repeat(80)}\n${text}\n\n`);
}
