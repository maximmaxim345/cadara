"""Start an assembled web app in a headless Chrome and wait until the app has drawn.

    ci/release-web-test.py SITE

Serves the folder SITE on this computer. The app sends `cadara-ready` once it has drawn, and the
page then takes its loading screen away. It does that after a while without the event too, so only
the event counts. The page says when the app can't start or has stopped. Needs Chrome and its chromedriver, which CHROMEWEBDRIVER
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

SECONDS = int(os.environ.get("WEB_TEST_SECONDS", "120"))
# An error shows within two seconds whether the app survived it.
SETTLE = 4
# Runs before the page does, so it can't miss the event.
LISTEN = 'addEventListener("cadara-ready", () => { window.webTestDrew = true; });'
STATE = """const loading = document.getElementById("loading");
const stopped = document.querySelector('dialog[role="alertdialog"]');
return [window.webTestDrew === true && document.querySelectorAll("canvas").length > 0,
    loading ? loading.className : null, loading ? document.getElementById("loading-text").textContent : "",
    stopped ? stopped.innerText : null];"""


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


def look(session):
    """Whether the app has drawn and the loading screen is gone. Exits when the app has stopped."""
    state = ask("POST", f"{session}/execute/sync", {"script": STATE, "args": []})
    drew, loading, text, stopped = state
    if stopped is not None:
        sys.exit(f"::error::The web app has stopped: {' '.join(stopped.split())}")
    if loading and "failed" in loading.split():
        sys.exit(f'::error::The web app does not start: "{text}"')
    return drew and loading is None, state


def wait(session):
    state = None
    for _ in range(SECONDS * 2):
        done, state = look(session)
        if done:
            return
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
            ask("POST", f"{session}/goog/cdp/execute", {"cmd": "Page.addScriptToEvaluateOnNewDocument", "params": {"source": LISTEN}})
            began = time.monotonic()
            ask("POST", f"{session}/url", {"url": f"http://127.0.0.1:{server.server_port}/"})
            wait(session)
            took = time.monotonic() - began
            time.sleep(SETTLE)
            look(session)
            print(f"The web app in {sys.argv[1]} drew after {took:.1f} s.")
        finally:
            ask("DELETE", session)
    finally:
        process.terminate()
        process.wait()


main()
