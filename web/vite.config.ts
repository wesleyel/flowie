// Builds the browser version: flowie-app compiled to wasm (web/pkg, from scripts/release/build-web.sh)
// and its Vite canvas/OPFS/PWA shell into web/dist, which `flowie-server serve --web web/dist`
// serves. `npm run dev` serves the sources and proxies /v1/ to FLOWIE_SERVER (default
// http://127.0.0.1:8787).
import { execSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import { writeIcons } from "./pwa-icons";

const here = fileURLToPath(new URL(".", import.meta.url));

/**
 * The app icon, from the repository's assets, as public/icon.png, and the installed app's icons
 * (pwa-icons.ts) in public/icons/ (all git-ignored).
 */
function icon(): Plugin {
  return {
    name: "flowie-icon",
    configResolved() {
      mkdirSync(join(here, "public"), { recursive: true });
      copyFileSync(join(here, "../assets/icon.png"), join(here, "public/icon.png"));
      writeIcons(join(here, "public/icons"));
    },
  };
}

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    return entry.isDirectory() ? files(path) : [path];
  });
}

/**
 * sw.js, with the list of files the build wrote for it to keep ahead of time, and a version from
 * the contents of all of them.
 */
function serviceWorker(): Plugin {
  let outDir = "";
  return {
    name: "flowie-service-worker",
    apply: "build",
    configResolved(config) {
      outDir = config.build.outDir;
    },
    closeBundle: {
      order: "post",
      handler() {
        const written = files(outDir)
          .map((path) => relative(outDir, path).split(sep).join("/"))
          .filter((path) => path !== "sw.js" && !path.endsWith(".map"))
          .sort();
        const hash = createHash("sha256");
        for (const path of written) hash.update(path).update("\0").update(readFileSync(join(outDir, path)));
        const precached = written.filter((path) => !/\.(woff|ttf)$/.test(path));
        const list = ["./", ...precached.map((path) => `./${path}`)];
        const source = readFileSync(join(here, "sw.js"), "utf8")
          .replace("self.__FLOWIE_FILES__", JSON.stringify(list))
          .replace("self.__FLOWIE_VERSION__", JSON.stringify(hash.digest("hex").slice(0, 16)));
        writeFileSync(join(outDir, "sw.js"), source);
      },
    },
  };
}

/** The version (the workspace's, Cargo.toml) and commit. */
function buildInfo(): Record<string, string> {
  const version = /^version = "([^"]+)"/m.exec(readFileSync(join(here, "../Cargo.toml"), "utf8"))?.[1] ?? "0.0.0";
  let commit = "dev";
  try {
    commit = execSync("git rev-parse --short HEAD", { cwd: here, encoding: "utf8" }).trim();
  } catch {
    // Not a git checkout.
  }
  return { __FLOWIE_VERSION__: JSON.stringify(version), __FLOWIE_COMMIT__: JSON.stringify(commit) };
}

export default defineConfig({
  define: buildInfo(),
  // Relative URLs, so the build works from any path on the server.
  base: "./",
  plugins: [icon(), serviceWorker()],
  worker: { format: "es", rolldownOptions: { output: { entryFileNames: "assets/worker-[hash].js" } } },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  server: {
    proxy: { "/v1": { target: process.env.FLOWIE_SERVER ?? "http://127.0.0.1:8787", changeOrigin: true } },
  },
});
