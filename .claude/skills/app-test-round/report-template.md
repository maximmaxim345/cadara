# Test round report template

Testers write their own report from this template. The orchestrator merges
the checked findings of all testers into one round report of the same shape
and adds the checker's verdict counts under the header.

---

# Test round <name> (<tester or "merged">)

Commit `<sha>`, debug build of `cargo build -p cadara --all-features`. Started `<date>`,
ended `<date>`, `<n>` shots. Window sizes and input: <sizes, mouse or
fingers>. Driven with one step per command file, 1 px click jitter, `ui*`
input on widgets. Every claim comes from a screenshot converted to PNG and
looked at, or from a `dump` line. Earlier reports read: <list>.

<Merged report only: checker verdicts, confirmed <n>, not reproduced <n>,
intended by the spec <n>, tester error <n>.>

## App log summary

Panics, kernel errors and warnings in the app log, with counts and what
caused them. Relaunches during the run. The slowest build seen.

## Findings, ordered by how much a user would feel them

### 1. <What goes wrong, in user words> (<user-visible bug | reachable but rare | theoretical>)

Setup: <the part or document it needs, from a fresh projects folder>.

Steps:
1. <driver lines or user actions, with coordinates>
2. ...

Expected: <what should happen, with the spec line when there is one>.

Seen: <what happened>.

Reproduced <2 of 2 | 1 of 2>, <from a fresh part | same document>.

Screenshot: `f-<short-name>.png`.

### 2. ...

## Seen once

One line each: what happened once and did not repeat, and what was tried to
repeat it.

## Known list status

One line per known item: still happens, fixed, or not judged and why.

## Checked and fine

What was tried and behaved as the spec says, grouped by part or area, with
enough detail that a recheck can skip it. For a real part, the steps that
worked without trouble out of all steps.

## Not covered

Flows of the brief not tried, and what the driver could not reach, each with
the reason.
