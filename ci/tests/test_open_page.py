"""Check in a browser that a page left open over a deployment still starts its workers.

Serves the web app of crates/cadara, or the folder or HTML file given, and swaps in another version
once the page has read its files. Takes the browser from BROWSER, Chrome or Firefox.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
from collections import Counter
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
PROGRAM = "/pkg/cadara_lib_bg.wasm"
GLUE = "/pkg/cadara_lib.js"
# The page tells the server what its module workers say, as only the app starts those.
WATCH = """<script>
  const tell = (what) => fetch("/tell", { method: "POST", body: JSON.stringify(what) });
  window.Worker = class extends Worker {
    constructor(url, options) {
      super(url, options);
      if (options?.type !== "module") return;
      tell({ started: performance.now() });
      this.addEventListener("error", (event) => tell({ failed: event.message ?? "no script" }));
      this.addEventListener("message", ({ data }) => {
        if (data.startFailed) tell({ failed: data.startFailed });
        if (data.part) tell({ built: performance.now() });
      });
    }
  };
</script>"""


class Site(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, page):
        super().__init__(("127.0.0.1", 0), Handler)
        self.page = page
        self.asked = Counter()
        self.said = {}
        self.done = threading.Event()


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, request, client, server):
        super().__init__(request, client, server, directory=server.page.parent)

    def log_message(self, *args):
        pass

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def answer(self, text, kind):
        body = text.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.partition("?")[0]
        self.server.asked[path] += 1
        if path == "/":
            html = self.server.page.read_text(encoding="utf-8")
            self.answer(html.replace("<head>", f"<head>{WATCH}", 1), "text/html")
        elif path == GLUE and self.server.asked[PROGRAM]:
            # The page has all its files, so the next version is deployed.
            self.answer("export default () => Promise.reject('the next version')", "text/javascript")
        else:
            super().do_GET()

    def do_POST(self):
        self.server.said |= json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.answer("", "text/plain")
        if {"built", "failed"} & self.server.said.keys():
            self.server.done.set()


def command(browser, profile, url):
    if "firefox" in Path(browser).name.lower():
        # Drawing without a graphics card, as on a CI machine.
        (profile / "user.js").write_text('user_pref("webgl.force-enabled", true);\n')
        return [browser, "--headless", "--no-remote", "--profile", str(profile), url]
    swiftshader = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
    return [browser, "--headless", "--no-sandbox", *swiftshader, f"--user-data-dir={profile}", url]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path, nargs="?", default=REPO / "crates/cadara")
    parser.add_argument("--seconds", type=int, default=120)
    args = parser.parse_args()
    browser = os.environ.get("BROWSER") or shutil.which("google-chrome")
    if not browser:
        sys.exit("Name a browser in BROWSER.")
    page = args.site if args.site.is_file() else args.site / "index.html"
    server = Site(page)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    profile = Path(tempfile.mkdtemp())
    # The example builds in a worker as soon as it opens.
    url = f"http://127.0.0.1:{server.server_port}/?open=lamp"
    quiet = subprocess.DEVNULL
    run = subprocess.Popen(command(browser, profile, url), stdout=quiet, stderr=quiet)
    try:
        server.done.wait(args.seconds)
    finally:
        run.terminate()
        try:
            run.wait(10)
        except subprocess.TimeoutExpired:
            run.kill()
            run.wait()
        # What the browser still writes while it ends stays behind.
        shutil.rmtree(profile, ignore_errors=True)
    said, asked = server.said, server.asked
    print(f"The page said {said} and asked for {dict(asked)}.")
    if "failed" in said:
        sys.exit("A worker of the open page did not start after a deployment.")
    if "built" not in said:
        sys.exit("No worker of the page built a model in time.")
    twice = [path for path, times in asked.items() if path.startswith("/pkg/") and times > 1]
    if twice:
        sys.exit(f"The page loaded more than once: {', '.join(twice)}")


if __name__ == "__main__":
    main()
