---
name: app-test-round
description: Run a test round of the real app with agents acting as users, who drive a debug build through the debug driver and report what breaks, then have a checker reproduce every finding. Use when asked to test the app like users would, to run a test round before a release, or to check a large UI change end to end.
---

# App test round

A test round puts agents in front of the real app as users. Testers drive one
debug build through the debug driver, look at every screenshot and write a
report. A checker reproduces every finding before it counts. You are the
orchestrator: you build once, brief the testers, run the checker, merge the
reports and turn the findings into work.

Read first: `CLAUDE.md` section "GUI Debugging: Drive the Real App" and
`docs/debug-driver.md` (the driver protocol, every `msg`, turning a shot into
a PNG). `CLAUDE.md` and `docs/specs/` are the spec testers judge against:
behavior that differs from them is a finding, behavior they describe is not.

Side files in this folder:
- `tester-brief.md`: the brief for one tester, with the coverage floor per area and persona.
- `checker-brief.md`: the brief for the checker.
- `report-template.md`: the report of a tester and of the whole round.

## 1. Set up

1. Pick the commit under test. Check it out in a detached worktree of its own, so no other work rebuilds the binary while testers run.
2. Build once there with `cargo build -p cadara --all-features` (a debug build has the driver). Every tester runs this one binary. Testers never build: each debug build tree takes tens of GB, and per tester builds filled the disk.
3. Give every tester its own scratch folder outside the repo, named after the tester, holding its command file, its projects folder, its app log and its shots. Never point a tester at the user's real projects folder (`~/Hinagata` or `~/CADara`).
4. Testers launch the binary by absolute path with `CADARA_DEBUG_DRIVER`, `CADARA_PROJECTS_DIR` and `CADARA_BACKGROUND=1` (hidden window), stderr into their app log. They note the pid and stop only that pid, never `pkill -f` on the binary path.
5. Run two or three testers at once. Each instance runs the modeling kernel and the renderer, so every extra one slows all apps, and a slow app makes testers misjudge timing. A wide sweep with a cheaper model can run more at once when its briefs give longer waits between steps.
6. Make a round folder outside version control for the reports and the screenshots of findings. Screenshots are large, keep them out of git.

## 2. Split the app

Give each tester one area or one persona, so that together they cover the app
without overlap. Areas that worked (their flows are in `tester-brief.md`):
- Sketch drawing
- Dimensions, constraints and parameters
- Bodies: Extrude, Revolve, Sweep and Loft
- Fillet, Chamfer, Shell and Hole
- Pattern, Mirror, Move, Datum and the Assembly
- Design tree, history, Undo and Esc
- Projects page, documents, tabs and Export
- Section, Measure and the view
- Phone and tablet with fingers

Personas that worked, each building real parts:
- A user coming from Fusion who models real parts with the mouse at a wide window, then edits them hard.
- An assembly builder who models three parts, places and joins them, at a wide window and at phone and tablet sizes.
- A touch user on a phone and a tablet, fingers only.
- A user who edits and recovers: reorders, suppresses, deletes, undoes, quits with drafts open and reopens.

Areas suit a wide sweep, also with a cheaper model. Personas building real
parts find what only shows on real geometry (curved faces, thin walls,
references that move after an early edit) and the visual problems an area
sweep misses. Before a release, run personas on a strong model.

Collect the known list before each round: open findings of earlier rounds and
items being fixed. Testers get it with the earlier reports, skip what it
holds and recheck each item briefly.

## 3. Brief the testers

Fill in `tester-brief.md` once per tester: the binary, its scratch folder, its
area or persona with its window sizes, the known list, the earlier reports and
where its report goes. Start the testers as subagents. They start no subagents
of their own, change no code, commit nothing and post nothing anywhere.

## 4. How a tester works

The tester brief carries these rules. Hold every report to them.
- One user step per command file, then wait until the file is gone plus 0.3 to 0.5 s, longer after a change that rebuilds the model.
- Clicks carry 1 or 2 px of jitter between press and release, and press and release come within about 0.1 s so no click turns into a long press.
- `move`, `press` and `release` reach only the viewport. Wherever a widget may sit under the pointer (buttons, rows, pills, value boxes) use `uimove`, `uipress` and `uirelease`. Fingers use `touch` and `uitouch`.
- Real clicks and keys first. `msg` only where a user action has no driver form, and the report says so.
- A shot after every meaningful step, converted to PNG and looked at, compared with what the spec says should show. `dump` confirms state.
- No native dialogs and no OS automation. Export with `msg export:<format>:<path>`.
- Every time comes from `date`.

What counts as a finding: a step that fails or warns wrongly, a wrong shape, a
pick that hits the wrong thing or can't be made, a preview that differs from
the result, anything slower than 2 s, a message that is wrong, unhelpful or
missing, rows or buttons that move under the pointer, and drawing or layout
glitches (overlaps, cut text, things out of view). A failed step that names a
cause is judged on whether the cause is true and the advice helps.

A tester repeats every finding once from a fresh part or document before it
reports it, and writes it as: steps from a fresh part, expected (with the spec
line when there is one), seen, screenshot path, and reproduced 2 of 2 or 1 of
2. What happened once goes under "Seen once".

## 5. Check the findings

Once the testers are done, start one checker on the same binary with
`checker-brief.md`. It reproduces every finding from its steps and gives a
verdict: confirmed, not reproduced, intended by the spec (quoting the line),
or tester error (saying what really happens). It merges duplicates across
reports and labels each confirmed finding as a user-visible bug, reachable but
rare, or theoretical. Only confirmed findings count.

Model strength: the checker runs on a strong model at medium effort. Testers
on a strong model build real parts and catch visual problems. A cheaper model
can test only with the coverage floor of `tester-brief.md` and a strong
checker behind it: without the floor cheap testers stopped after a few
minutes, and about half of their findings did not hold up.

When the tip moved during the round, the checker also runs each confirmed
finding on a build of the tip and says whether it is still there.

## 6. Report

Merge the checked findings into one round report from `report-template.md`,
ordered by how much a user would feel them, each with its label, steps,
expected, seen, screenshot and repro count. Keep every tester's "Checked and
fine" and "Not covered": the next round starts from them.

## 7. After the round

- Group the user-visible and reachable findings into fix branches by area, modeling findings apart from UI findings, each brief carrying its findings' steps. Skip theoretical ones unless asked for them.
- A feature the app lacks is not a bug. It becomes an issue for later.
- Once the fixes merge, run a recheck round on the fixed build: one tester rechecks only the fixed findings from their steps, plus a smoke pass (a part from sketch to export, an undo, a relaunch with a draft open). A fix that covers only part of a finding comes back as a finding.

## Lessons

- Stop instances by pid only, since a `pkill -f` on the shared binary path stops every tester's app.
- Build once and share the binary, since per tester build trees filled the disk.
- One step per command file, since batched lines apply in one tick, hide timing bugs and invent others (keys one tick apart).
- Take a second shot before reporting a glitch seen in one shot, since `shot` can show a stale layer.
- Use `ui*` input wherever a widget may lie under the pointer, since viewport input never reaches widgets and the click looks missed.
- Read coordinates off shots in window-logical pixels, since the driver takes logical ones and a shot may come out at the display's physical size.
- Do mouse checks before finger checks, or send `msg density:off`, since touch density stays on after the first finger lifts.
- Check a problem seen only through a `msg` with the real click, since some `msg` paths behave unlike the user's.
- List what the driver can't reach (a tooltip, an overlay) under "Not covered", since a missing reaction there says nothing about the app.
- Relaunch once mid round with a draft open, since recovery bugs show only there.
- Give testers the known list and the earlier reports, since they then spend their time on new problems.
- Give every tester a coverage floor and a time cap from `date`, since testers misjudge how long they worked and stop early.
- Run a strong model for visual checks, since cheaper testers missed overlaps and icons that read wrong.
