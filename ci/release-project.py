"""Puts a `.cadara` archive into a projects folder as a project the app finds there when it starts.

Usage: release-project.py ARCHIVE.cadara PROJECTS NAME
"""

import pathlib
import sys
import zipfile
import zlib

archive, projects, name = sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3]
attachments = projects / ".library" / "attachments"
attachments.mkdir(parents=True, exist_ok=True)
(projects / name).mkdir()
with zipfile.ZipFile(archive) as packed:
    (projects / name / "project.log").write_bytes(packed.read("project.log"))
    for entry in packed.namelist():
        folder, _, attachment = entry.partition("/")
        if folder == "attachments" and attachment.isalnum():
            (attachments / attachment).write_bytes(zlib.compress(packed.read(entry)))
