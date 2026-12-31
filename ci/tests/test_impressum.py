"""Exercise the hosted and downloadable editor packaging commands."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


class WebPackageTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

        # Use the real page, loader and licenses with a tiny stand-in for wasm-pack.
        self.script = self.root / "ci/assemble-web.py"
        self.script.parent.mkdir()
        shutil.copyfile(REPO / "ci/assemble-web.py", self.script)
        app = self.root / "crates/cadara"
        pkg = app / "pkg"
        pkg.mkdir(parents=True)
        for path in ("LICENSE", "crates/icara", "crates/sketch-text"):
            (self.root / path).symlink_to(REPO / path)
        for name in ("index.html", "loading.js", "env.js", "favicon.svg"):
            (app / name).symlink_to(REPO / "crates/cadara" / name)
        (pkg / "cadara_lib.js").touch()
        (pkg / "cadara_lib_bg.wasm").write_bytes(b"wasm")

    def assemble(self, *args):
        out = self.root / "editor"
        subprocess.run([sys.executable, self.script, out, *args], check=True)
        html = (out / "index.html").read_text(encoding="utf-8")
        self.assertIn("<title>Hinagata</title>", html)
        self.assertIn('name="program-bytes" content="4"', html)
        self.assertNotIn('src="./loading.js"', html)
        self.assertEqual((out / "pkg/cadara_lib_bg.wasm").read_bytes(), b"wasm")
        return out, html

    def test_hosted_editor_links_to_the_notice_on_the_website(self):
        out, html = self.assemble("--site")
        self.assertIn(
            'id="privacy" href="https://hinagata.app/privacy/" '
            'target="_blank" rel="noopener noreferrer"',
            html,
        )
        self.assertIn(
            'id="impressum" href="https://hinagata.app/impressum/" '
            'target="_blank" rel="noopener noreferrer"',
            html,
        )
        self.assertCountEqual(
            [path.name for path in out.iterdir()],
            ["index.html", "env.js", "favicon.svg", "pkg", "licenses"],
        )
        notices = [REPO / "LICENSE"]
        notices.extend(REPO.glob("crates/icara/fonts/*-LICENSE*"))
        notices.extend(REPO.glob("crates/sketch-text/fonts/*-LICENSE*"))
        for path in notices:
            self.assertEqual((out / "licenses" / path.name).read_bytes(), path.read_bytes())

    def test_download_leaves_out_the_notice(self):
        out, html = self.assemble()
        self.assertNotIn('id="privacy"', html)
        self.assertNotIn("impressum", html.lower())
        self.assertCountEqual(
            [path.name for path in out.iterdir()],
            ["index.html", "env.js", "favicon.svg", "pkg"],
        )


if __name__ == "__main__":
    unittest.main()
