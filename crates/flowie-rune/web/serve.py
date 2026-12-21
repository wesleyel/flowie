"""Run a local Flowie bundle. A fixed loopback origin keeps the browser notebook stable."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import sys
from urllib.parse import unquote, urlsplit
import webbrowser

TYPES = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".wasm": "application/wasm",
    ".png": "image/png",
    ".ttf": "font/ttf",
    ".txt": "text/plain; charset=utf-8",
}

def assets(root):
    """Only serve known public assets from a built site. Never list directories."""
    found = {}
    for name in ("index.html", "loader.js", "storage.js", "flowie.js",
                 "flowie_bg.wasm", "icon-192.png", "apple-touch-icon.png",
                 "Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf",
                 "Inter-LICENSE.txt", "IBMPlexMono-LICENSE.txt",
                 "fonts/FlowieSymbols.ttf", "fonts/NotoSansSC.OFL.txt"):
        file = root / name
        if not file.is_file() or not file.resolve().is_relative_to(root):
            raise ValueError(f"Missing bundle asset {name}")
        found["/" + name] = file
    for file in (root / "snippets").rglob("*.js"):
        if file.is_file() and file.resolve().is_relative_to(root):
            found["/" + file.relative_to(root).as_posix()] = file
    found["/"] = found["/index.html"]
    return found

class Site(BaseHTTPRequestHandler):
    def do_HEAD(self):
        self.send_asset(False)

    def do_GET(self):
        self.send_asset(True)

    def send_asset(self, body):
        if self.headers.get("Host", "") != self.server.authority:
            self.send_error(403)
            return
        url = urlsplit(self.path)
        file = self.server.assets.get(unquote(url.path))
        if url.netloc or url.scheme or file is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", TYPES[file.suffix])
        self.send_header("Content-Length", str(file.stat().st_size))
        self.send_header("Cache-Control", "no-cache")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("Referrer-Policy", "no-referrer")
        self.end_headers()
        if body:
            try:
                with file.open("rb") as f:
                    shutil.copyfileobj(f, self.wfile)
            except (BrokenPipeError, ConnectionResetError):
                pass

def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--port", type=int, default=41736)
    parser.add_argument("--open", action="store_true", help="Open the default browser")
    parser.add_argument("--stop-file", type=Path, help="Exit when this file exists (tests)")
    args = parser.parse_args()
    files = assets(args.bundle.resolve())
    try:
        server = ThreadingHTTPServer(("127.0.0.1", args.port), Site)
    except OSError as err:
        print(f"Cannot start Flowie at 127.0.0.1:{args.port}. {err}", file=sys.stderr)
        return 2
    with server:
        server.authority = f"127.0.0.1:{server.server_port}"
        server.assets = files
        url = f"http://{server.authority}/"
        print(f"Flowie is running at {url}", flush=True)
        print("Keep this window open while editing. Press Ctrl+C to quit.", flush=True)
        if args.open:
            webbrowser.open(url)
        try:
            if args.stop_file:
                server.timeout = 1
                while not args.stop_file.is_file():
                    server.handle_request()
            else:
                server.serve_forever()
        except KeyboardInterrupt:
            pass
    return 0

if __name__ == "__main__":
    raise SystemExit(run())
