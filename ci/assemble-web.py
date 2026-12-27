"""Assemble the web app for Pages or a downloadable web package."""

import argparse
import shutil
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]
app = root / "crates/cadara"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("out", type=Path)
parser.add_argument("--site", action="store_true", help="Include licenses and links to the privacy and legal notices")
args = parser.parse_args()
out = args.out
wasm = app / "pkg/cadara_lib_bg.wasm"
html = (app / "index.html").read_text(encoding="utf-8")
loading = (app / "loading.js").read_text(encoding="utf-8")

# Start drawing without another request. A compressed download doesn't tell
# the browser how many unpacked bytes to expect, so give it the size here.
tag = '<script src="./loading.js"></script>'
size = 'name="program-bytes" content="0"'
if html.count(tag) != 1 or html.count(size) != 1:
    sys.exit("Expected one loading script and one program size in index.html")
if "</script" in loading.lower():
    sys.exit("A closing script tag in loading.js would end the inline script")
html = html.replace(size, f'name="program-bytes" content="{wasm.stat().st_size}"')
html = html.replace(tag, f"<script>\n{loading}</script>")

if args.site:
    # Settings opens the notice in a new tab so the current project stays open.
    links = (
        '<a hidden id="privacy" href="https://hinagata.app/privacy/" '
        'target="_blank" rel="noopener noreferrer">Privacy</a>'
        '<a hidden id="impressum" href="https://hinagata.app/impressum/" '
        'target="_blank" rel="noopener noreferrer">Impressum</a>'
    )
    if html.count("<body>") != 1:
        sys.exit("Expected one body in index.html")
    html = html.replace("<body>", f"<body>\n    {links}")

out.mkdir(parents=True)
(out / "pkg").mkdir()
(out / "index.html").write_text(html, encoding="utf-8")
shutil.copyfile(app / "favicon.svg", out / "favicon.svg")
shutil.copyfile(app / "env.js", out / "env.js")
shutil.copyfile(app / "pkg/cadara_lib.js", out / "pkg/cadara_lib.js")
shutil.copyfile(wasm, out / "pkg" / wasm.name)

# Release packaging supplies its own notices for downloads.
if args.site:
    licenses = out / "licenses"
    licenses.mkdir()
    shutil.copyfile(root / "LICENSE", licenses / "LICENSE")
    for fonts in ("crates/icara/fonts", "crates/sketch-text/fonts"):
        notices = list((root / fonts).glob("*-LICENSE*"))
        if not notices:
            sys.exit(f"Missing font licenses in {fonts}")
        for notice in notices:
            shutil.copyfile(notice, licenses / notice.name)
