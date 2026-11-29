// Every `{{key:<id>}}` in the tutorials (crates/flowie-app/tutorial/*.md) names a command in
// the browser's keymap (src/app/keymap.ts), so its hint shows keys and not a raw id.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const here = new URL("..", import.meta.url).pathname;
const keymap = readFileSync(join(here, "src/app/keymap.ts"), "utf8");
const ids = new Set([...keymap.matchAll(/\bb\("([a-z0-9-]+)"/g)].map((m) => m[1]));
const dir = join(here, "../crates/flowie-app/tutorial");
let missing = 0;
for (const file of readdirSync(dir).filter((f) => f.endsWith(".md"))) {
  for (const [, id] of readFileSync(join(dir, file), "utf8").matchAll(/\{\{key:([a-z0-9-]+)\}\}/g)) {
    if (!ids.has(id)) {
      console.error(`check-keys: tutorial/${file} uses {{key:${id}}}, which src/app/keymap.ts doesn't have`);
      missing++;
    }
  }
}
if (missing) process.exit(1);
console.log(`check-keys: ${ids.size} commands; the tutorials' keys are all there`);
