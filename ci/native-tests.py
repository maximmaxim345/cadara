#!/usr/bin/env python3
"""Builds and runs the native tests of the workspace in batches.

Every test program links OpenCASCADE, and with one per test file they filled the disk of a GitHub
runner. The larger crates join their files into suites now. Should the programs outgrow a batch
again, each batch is built, run and deleted before the next one. Arguments go to
`cargo nextest run`. CADARA_TEST_BATCH sets the size of a batch.
"""

import json
import os
import re
import subprocess
import sys

BATCH = int(os.environ.get("CADARA_TEST_BATCH", "120"))
WORKSPACE = ["--workspace", "--all-features"]
COLOR = re.compile(r"\x1b\[[0-9;]*m")


def cargo(*args):
    return json.loads(subprocess.check_output(["cargo", *args], encoding="utf-8"))


def run(targets):
    """Runs the tests of `targets`, `True` and the lines on failures and the summary."""
    command = ["cargo", "nextest", "run", *WORKSPACE, "--no-tests=pass", *sys.argv[1:], *targets]
    told = []
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as tests:
        for line in tests.stdout:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
            plain = COLOR.sub("", line.decode("utf-8", "replace")).rstrip()
            if re.match(r" +(FAIL|TIMEOUT|SIG\w+|Summary) ", plain):
                told.append(plain)
    return tests.returncode == 0, list(dict.fromkeys(told))


def remove_programs(targets):
    """Deletes the test programs of `targets`."""
    listed = cargo(
        "nextest", "list", *WORKSPACE, *targets, "--list-type", "binaries-only", "--message-format", "json"
    )
    for program in listed["rust-binaries"].values():
        if program["kind"] == "test":
            path = program["binary-path"]
            for file in (path, os.path.splitext(path)[0] + ".pdb"):
                if os.path.exists(file):
                    os.remove(file)


def main():
    packages = cargo("metadata", "--no-deps", "--format-version", "1")["packages"]
    tests = {t["name"] for p in packages for t in p["targets"] if "test" in t["kind"]}
    names = sorted(tests)
    batches = [[f"--test={name}" for name in names[i : i + BATCH]] for i in range(0, len(names), BATCH)]
    # check-inline-tests.sh keeps tests out of src/. Explicit --lib and --bins
    # would force Cargo to link the empty harnesses even with test = false.
    batches[0].append("--examples")

    passed, told = True, []
    for number, targets in enumerate(batches, 1):
        print(f"Batch {number} of {len(batches)}", flush=True)
        fine, lines = run(targets)
        passed &= fine
        told += [f"batch {number}: failed"] if not fine and not lines else lines
        try:
            remove_programs(targets)
        except subprocess.CalledProcessError:
            print("The programs of this batch did not build.", flush=True)
    print("All batches:", *told, sep="\n", flush=True)
    return 0 if passed else 1


sys.exit(main())
