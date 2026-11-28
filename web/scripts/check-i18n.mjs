// Checks the browser's own text (src/i18n/locales/<feature>.<code>.json): every feature has a
// file per language, both languages have the same keys with the same placeholders and plural
// forms, and every `t("web.…")` written in src/ names a key that exists. The desktop catalogs
// it also reads are checked by `cargo test -p flowie-app i18n`. Run by `npm run check`.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const web = fileURLToPath(new URL("..", import.meta.url));
const src = join(web, "src");
const dir = join(src, "i18n/locales");
const LOCALES = ["en", "zh-CN"];
const errors = [];

/** `{ "a": { "b": "x" } }` as `[["a.b", "x"]]`; plurals (`one`/`other`) stay objects. */
function flatten(group, prefix = "") {
  return Object.entries(group).flatMap(([key, value]) => {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === "string") return [[path, value]];
    if (value && typeof value === "object") {
      const keys = Object.keys(value);
      if (keys.includes("other") && keys.every((k) => k === "one" || k === "other")) return [[path, value]];
      return flatten(value, path);
    }
    errors.push(`${path}: not text or a group`);
    return [];
  });
}

function placeholders(message) {
  const texts = typeof message === "string" ? [message] : Object.values(message);
  return [...new Set(texts.flatMap((text) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1])))].sort().join(",");
}

const shape = (message) => (typeof message === "string" ? "text" : `plural(${Object.keys(message).sort().join(",")})`);

// feature → locale → Map(key → message)
const catalogs = new Map();
for (const name of readdirSync(dir).sort()) {
  const match = /^([\w-]+)\.([\w-]+)\.json$/.exec(name);
  if (!match || !LOCALES.includes(match[2])) {
    errors.push(`i18n/locales/${name}: expected <feature>.<${LOCALES.join("|")}>.json`);
    continue;
  }
  let messages;
  try {
    messages = new Map(flatten(JSON.parse(readFileSync(join(dir, name), "utf8"))));
  } catch (error) {
    errors.push(`i18n/locales/${name}: ${error.message}`);
    continue;
  }
  if (!catalogs.has(match[1])) catalogs.set(match[1], new Map());
  catalogs.get(match[1]).set(match[2], messages);
}

const known = new Set();
for (const [feature, byLocale] of catalogs) {
  const [base, ...others] = LOCALES;
  for (const code of LOCALES) if (!byLocale.has(code)) errors.push(`${feature}: no ${feature}.${code}.json`);
  const reference = byLocale.get(base) ?? new Map();
  for (const key of reference.keys()) known.add(`web.${feature}.${key}`);
  for (const code of others) {
    const messages = byLocale.get(code);
    if (!messages) continue;
    for (const [key, message] of reference) {
      const other = messages.get(key);
      if (other === undefined) errors.push(`web.${feature}.${key}: missing in ${code}`);
      else if (placeholders(other) !== placeholders(message))
        errors.push(`web.${feature}.${key}: placeholders {${placeholders(message)}} in ${base}, {${placeholders(other)}} in ${code}`);
      else if (shape(other) !== shape(message)) errors.push(`web.${feature}.${key}: ${shape(message)} in ${base}, ${shape(other)} in ${code}`);
    }
    for (const key of messages.keys()) if (!reference.has(key)) errors.push(`web.${feature}.${key}: in ${code} but not in ${base}`);
  }
}

function sources(path) {
  return readdirSync(path, { withFileTypes: true }).flatMap((entry) => {
    const full = join(path, entry.name);
    if (entry.isDirectory()) return sources(full);
    return /\.(ts|tsx)$/.test(entry.name) ? [full] : [];
  });
}

// `t("web.x.y")` and `t('web.x.y')` outside comments (blanked, keeping line numbers); keys built
// at run time (template literals) aren't checked.
for (const file of sources(src)) {
  const text = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, (comment) => comment.replace(/[^\n]/g, " "));
  for (const match of text.matchAll(/\bt\(\s*(["'])(web\.[\w.-]+)\1/g)) {
    if (!known.has(match[2])) {
      const line = text.slice(0, match.index).split("\n").length;
      errors.push(`${relative(web, file)}:${line}: no text for ${match[2]}`);
    }
  }
}

if (errors.length) {
  console.error(`check-i18n: ${errors.length} problem${errors.length === 1 ? "" : "s"}\n  ${errors.join("\n  ")}`);
  process.exit(1);
}
console.log(`check-i18n: ${known.size} browser keys in ${catalogs.size} features, ${LOCALES.join(" and ")} match`);
