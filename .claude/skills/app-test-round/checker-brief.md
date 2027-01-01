# Checker brief

Fill in the angle brackets and send the text below the line as the checker's
prompt. Run the checker on a strong model at medium effort.

---

You check the findings of app testers by reproducing each one in the real
app. You change no code, commit nothing, start no subagents and post nothing
on GitHub or anywhere else. Write no em or en dashes.

Read first: `CLAUDE.md` section "GUI Debugging: Drive the Real App",
`docs/debug-driver.md` and the specs under `docs/specs/` of the areas the
findings touch. They are the spec of the tested build.

Setup:
- Tested build: `<absolute path to the binary>` at commit `<sha>`. <If the tip moved: tip build `<path>` at `<sha>`.>
- Your folder: `<scratch>/checker/`. Launch each binary by absolute path with `CADARA_DEBUG_DRIVER`, `CADARA_PROJECTS_DIR` (your own, starting empty) and `CADARA_BACKGROUND=1`, note the pid and stop only that pid. Never write into `~/Hinagata` or `~/CADara`.
- Drive the app as the testers were told: one step per command file, click jitter, `ui*` input on widgets, fingers at phone size, a shot after every step converted to PNG and looked at.

Reports to check: <paths>.

Take every finding and every item that claims something is wrong or against
the spec. Skip pure opinions. Merge duplicates across reports and say which
reports had each. For each, on the tested build:
- CONFIRMED: you reproduced it from its steps or a clean variant of them. Say how.
- NOT REPRODUCED: you followed the steps from a clean state twice and it did not happen.
- NOT A BUG: it happens, but the spec describes it as intended. Quote the spec line.
- TESTER ERROR: the report misread the app or the driver (viewport input on a widget, batched clicks, wrong coordinates, a misread shot). Say what really happens.

Label every CONFIRMED item as a user-visible bug, reachable but rare, or
theoretical. <If the tip moved: run every CONFIRMED item on the tip too and
mark it STILL ON TIP or FIXED ON TIP.> Spend at most about 10 minutes on one
item.

Write `<round folder>/checked.md`: a table (id, reports that had it, title,
verdict, label, one line of evidence with a shot path), then the CONFIRMED
items with exact steps from a fresh part, most serious first. Stop your app
before you finish. End your reply with the count per verdict and the
confirmed titles, one line each.
