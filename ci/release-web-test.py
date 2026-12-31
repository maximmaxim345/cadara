"""Start an assembled web app in a headless Chrome and wait until the app has drawn.

    ci/release-web-test.py SITE

Serves the folder SITE on this computer. The page takes its loading screen away once the app has
drawn, and says there when it can't start. Needs Chrome and its chromedriver, which CHROMEWEBDRIVER
names the folder of, as GitHub's runners do, or PATH holds.
"""

import functools
import http.server
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import urllib.request

SECONDS = 120
STATE = """const loading = document.getElementById("loading");
return [document.querySelectorAll("canvas").length, loading ? loading.className : null,
    loading ? document.getElementById("loading-text").textContent : ""];"""


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


def ask(method, url, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data, {"Content-Type": "application/json"}, method=method)
    with urllib.request.urlopen(request, timeout=SECONDS) as answer:
        return json.load(answer)["value"]


def ready(driver):
    for _ in range(100):
        try:
            if ask("GET", f"{driver}/status")["ready"]:
                return
        except OSError:
            pass
        time.sleep(0.1)
    sys.exit("chromedriver does not answer.")


def wait(session):
    state = None
    for _ in range(SECONDS * 2):
        state = ask("POST", f"{session}/execute/sync", {"script": STATE, "args": []})
        canvases, loading, text = state
        if loading is None and canvases:
            return
        if loading and "failed" in loading.split():
            sys.exit(f'::error::The web app does not start: "{text}"')
        time.sleep(0.5)
    sys.exit(f"::error::The web app did not draw within {SECONDS} s: {state}")


def main():
    if len(sys.argv) != 2 or not os.path.isfile(os.path.join(sys.argv[1], "index.html")):
        sys.exit("usage: ci/release-web-test.py SITE, a folder with the index.html of the web app")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=sys.argv[1]))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    folder = os.environ.get("CHROMEWEBDRIVER")
    binary = shutil.which("chromedriver", path=folder) if folder else shutil.which("chromedriver")
    if not binary:
        sys.exit("There is no chromedriver.")
    with http.server.HTTPServer(("127.0.0.1", 0), Quiet) as free:
        port = free.server_port
    driver = f"http://127.0.0.1:{port}"
    process = subprocess.Popen([binary, f"--port={port}", "--log-level=WARNING"])
    try:
        ready(driver)
        options = {"args": ["--headless=new", "--enable-unsafe-swiftshader", "--window-size=1280,800"]}
        if os.environ.get("CHROME_BINARY"):
            options["binary"] = os.environ["CHROME_BINARY"]
        capabilities = {"capabilities": {"alwaysMatch": {"browserName": "chrome", "goog:chromeOptions": options}}}
        session = f"{driver}/session/{ask('POST', f'{driver}/session', capabilities)['sessionId']}"
        try:
            began = time.monotonic()
            ask("POST", f"{session}/url", {"url": f"http://127.0.0.1:{server.server_port}/"})
            wait(session)
            print(f"The web app in {sys.argv[1]} drew after {time.monotonic() - began:.1f} s.")
        finally:
            ask("DELETE", session)
    finally:
        process.terminate()
        process.wait()


main()
