// The tests' servers:
// 1. flowie-server (built when missing) with a fresh database in a temporary folder, one device
//    token (in FLOWIE_E2E_TOKEN), serving web/dist on 127.0.0.1:8799.
// 2. A plain static file server on 127.0.0.1:8798 serving web/dist under /flowie/app/ (no API),
//    exercising subpath static hosting (like GitHub Pages) and cross-origin sync over CORS.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";

const here = new URL("..", import.meta.url).pathname;
const root = join(here, "..");
const dist = join(here, "dist");

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".webmanifest": "application/manifest+json; charset=utf-8",
  ".wasm": "application/wasm",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".otf": "font/otf",
  ".ttf": "font/ttf",
  ".txt": "text/plain; charset=utf-8",
};

export default async function setup(): Promise<() => Promise<void>> {
  if (!existsSync(join(dist, "index.html"))) throw new Error("build the browser version first: scripts/release/build-web.sh");
  const bin = process.env.FLOWIE_SERVER_BIN ?? join(root, "target/debug/flowie-server");
  if (!process.env.FLOWIE_SERVER_BIN) execFileSync("cargo", ["build", "-p", "flowie-server", "--locked"], { cwd: root, stdio: "inherit" });
  const dir = mkdtempSync(join(tmpdir(), "flowie-e2e-"));
  const db = join(dir, "server.sqlite");
  process.env.FLOWIE_E2E_TOKEN = execFileSync(bin, ["token", "add", "e2e", "--db", db], { encoding: "utf8" }).trim();
  process.env.FLOWIE_E2E_SERVER = "http://127.0.0.1:8799";
  process.env.FLOWIE_E2E_STATIC = "http://127.0.0.1:8798/flowie/app/";

  const server = spawn(bin, ["serve", "--db", db, "--blobs", join(dir, "blobs"), "--listen", "127.0.0.1:8799", "--web", dist], { stdio: "inherit" });

  const staticHost = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1:8798");
    if (url.pathname === "/flowie/app") {
      res.writeHead(301, { Location: "/flowie/app/" });
      res.end();
      return;
    }
    if (!url.pathname.startsWith("/flowie/app/")) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    const rel = normalize(url.pathname.slice("/flowie/app/".length) || "index.html").replace(/^(\.\.(\/|\\|$))+/, "");
    const file = join(dist, rel);
    if (!file.startsWith(dist) || !existsSync(file) || statSync(file).isDirectory()) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    res.writeHead(200, {
      "Content-Type": TYPES[extname(file)] ?? "application/octet-stream",
      "Cache-Control": "no-cache",
    });
    res.end(readFileSync(file));
  });
  await new Promise<void>((resolve) => staticHost.listen(8798, "127.0.0.1", resolve));

  for (let i = 0; ; i++) {
    try {
      if ((await fetch("http://127.0.0.1:8799/v1/health")).ok) break;
    } catch {
      // Not listening yet.
    }
    if (i > 100) throw new Error("flowie-server didn't start");
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  return async () => {
    server.kill();
    await new Promise<void>((resolve) => staticHost.close(() => resolve()));
    rmSync(dir, { recursive: true, force: true });
  };
}
