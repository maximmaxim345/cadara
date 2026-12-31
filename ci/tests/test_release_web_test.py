"""Try ci/release-web-test.py on the real page with stand-ins for the app. Needs Chrome, as it does."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
CANVAS = 'document.body.append(document.createElement("canvas"));'
DRAWN = 'dispatchEvent(new CustomEvent("cadara-ready", { detail: null }));'
STOP = 'setTimeout(() => { throw new Error("stopped"); });'


class ReleaseWebTest(unittest.TestCase):
    def start(self, app):
        """Run the test on a page whose program does what the script `app` does."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            page = root / "crates/cadara"
            (page / "pkg").mkdir(parents=True)
            (root / "ci").mkdir()
            shutil.copyfile(REPO / "ci/assemble-web.py", root / "ci/assemble-web.py")
            for name in ("index.html", "loading.js", "env.js", "favicon.svg"):
                shutil.copyfile(REPO / "crates/cadara" / name, page / name)
            (page / "pkg/cadara_lib.js").write_text(f"export default async function init() {{ {app} }}\n", encoding="utf-8")
            (page / "pkg/cadara_lib_bg.wasm").write_bytes(b"wasm")
            subprocess.run([sys.executable, root / "ci/assemble-web.py", root / "site"], check=True)
            return subprocess.run(
                [sys.executable, REPO / "ci/release-web-test.py", root / "site"],
                env={**os.environ, "WEB_TEST_SECONDS": "15"},
                capture_output=True,
                text=True,
            )

    def refuses(self, app, message):
        run = self.start(app)
        self.assertNotEqual(run.returncode, 0, run.stdout)
        self.assertIn(message, run.stderr)

    def test_an_app_that_draws_passes(self):
        run = self.start(CANVAS + DRAWN)
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_an_app_that_stops_before_its_first_frame_fails(self):
        self.refuses(CANVAS + STOP, "Hinagata has stopped working")

    def test_an_app_that_stops_right_after_its_first_frame_fails(self):
        self.refuses(CANVAS + DRAWN + STOP, "Hinagata has stopped working")

    def test_an_app_that_never_says_it_drew_fails(self):
        self.refuses(CANVAS, "did not draw within 15 s")

    def test_an_app_that_does_not_start_fails(self):
        self.refuses(STOP, "Hinagata could not start")


if __name__ == "__main__":
    unittest.main()
