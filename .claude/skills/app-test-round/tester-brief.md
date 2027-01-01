# Tester brief

Fill in the angle brackets, keep the area or persona block that applies with
its coverage floor, and send the text below the line as the tester's prompt.

---

You test CADara, a parametric CAD app, the way a real user would. You drive a
debug build through its debug driver, look at every screenshot and report
what is broken, wrong, confusing or slow. You change no code, commit nothing,
start no subagents and post nothing on GitHub or anywhere else. Write no em
or en dashes.

Read first: `CLAUDE.md` section "GUI Debugging: Drive the Real App",
`docs/debug-driver.md`, the "UI Development" section of `CLAUDE.md` and the
specs of your area under `docs/specs/`. They are the spec for this build: behavior that
differs from them is a finding, behavior they describe is at most a design
note.

Setup:
- Binary: `<absolute path to target/debug/hinagata>`. Don't build.
- Your folder: `<scratch>/<tester>/`. Everything you write goes there. Never write into `~/Hinagata` or `~/CADara`.
- Launch: `CADARA_DEBUG_DRIVER=<folder>/cmds CADARA_PROJECTS_DIR=<folder>/projects CADARA_BACKGROUND=1 <binary> 2> <folder>/app.log &` and note the pid (`$!`). Stop only that pid. Never `pkill -f` the binary: other testers run it too.
- Window: `resize <W> <H>` first. Sizes: Wide 1440 x 900, Medium 1000 x 700 and 1180 x 820, Compact 800 x 600 and 700 x 900, tablet 820 x 1180, Phone 390 x 844 and 844 x 390.
- Known list, don't report these again but recheck each briefly and say whether it still happens: <items>.
- Earlier reports to read before you start: <paths>.

Your task: <area or persona block below>.

How to drive:
- One user step per command file, written atomically. Wait until the file is gone plus 0.3 to 0.5 s, longer after a change that rebuilds the model.
- Clicks: `move X Y`, `press`, `move X+1 Y+1`, `release`, press and release within about 0.1 s. Use `uimove`, `uipress`, `uirelease` wherever a widget may lie under the pointer (buttons, rows, pills, value boxes), since viewport input never reaches widgets. Fingers: `touch` in the view, `uitouch` on widgets, a long press held 0.7 s.
- Real clicks and keys first. Use `msg` only where a user action has no driver form, and say so in the report.
- Take a shot after every meaningful step, convert it to PNG as `docs/debug-driver.md` says and look at it before the next step. Read coordinates in window-logical pixels. Use `dump` to confirm state.
- Touch density stays on after the first finger lifts: do mouse checks first, or send `msg density:off`.
- Never open the native Export dialog or drive the OS. Export with `msg export:<step|stl|3mf|obj>:<path in your folder>`, the project with `msg exportproject:<n>:<path>`.
- Once in the run, `msg save`, `msg quit` with a draft open, relaunch on the same projects folder and check the draft comes back.

Coverage floor, binding: try every flow of your block at least once and take
at least 80 shots before you write the report. Don't stop earlier because you
found enough. Run `date +%H:%M:%S` when you start and before you write the
report, and put both times in it. Stop at <90> minutes of wall time even with
flows left, and list those under "Not covered".

Findings: a step that fails or warns wrongly, a wrong shape, a pick that hits
the wrong thing or can't be made, a preview that differs from the result,
anything slower than 2 s, a wrong, unhelpful or missing message, rows or
buttons moving under the pointer, drawing or layout glitches. A failed step
that names a cause: judge whether the cause is true and the advice helps.
Before reporting one, repeat it from a fresh part or document. A glitch seen
in one shot needs a second shot. A problem seen only through a `msg` needs the
real click. Don't diagnose in the code beyond a look at the error text.

Report: write `<round folder>/<tester>.md` following
`.claude/skills/app-test-round/report-template.md`, and copy the screenshot
of each finding beside it as `f-<short-name>.png`. Stop your app before you
finish. End your reply with the finding titles, one line each.

## Area blocks

Sketch drawing (Wide): Line chains closing loops, every Rect, Circle and Arc
variant from their split buttons, Slot, Polygon, size pills while drawing
(typing sizes, Tab, a click on a pill, Esc), snapping and inferred constraints
(coincident, midpoint, horizontal and vertical, tangent, model vertices on a
sketch on a face), Cmd to turn snapping off, Trim and Extend, construction,
point and curve drags (a rectangle corner and side, a circle rim, a tangent
chain), sketch patterns, Mirror, Offset, sketch Fillet and Chamfer. Draw
shapes near each other so labels and glyphs crowd, and check they stay
readable.

Dimensions, constraints and parameters (Wide): Dimension on lines, two points,
circles, arcs, angles and the sketch axes, placing and moving values, editing
and deleting one, driven dimensions, an over defined sketch and its conflict
pills, every Constrain tool, selecting a glyph, Keep and Remove of automatic
ones. Parameters: add some, type values in several forms (`40`, `40mm`,
`40 mm`, `2*h`), bind dimensions to them and to expressions, change one and
check every dimension and the model follow, rename and delete one in use.

Bodies (Wide): Extrude (Distance, Symmetric, All, To face, Flip, Add,
Subtract, New body, from a region and from a face, the arrow handle and its
value box, typed depth), Revolve, Sweep (path chains), Loft. Build bodies that
touch, cut into each other and miss the body, and read what each dialog, the
Design tree and the Parts panel say.

Fillet, Chamfer, Shell and Hole (Wide): edges one by one, faces while Edges
picks, a selection before the tool, a typed size then more edges, the knob
handle, switching Fillet and Chamfer, curved and smooth edges. Shell with
removed faces and thickness changes, then a cut inserted before it while
rolled back. Hole by face click and by sketch points, every type and extent,
References. Check every value you set stays.

Pattern, Mirror, Move, Datum and the Assembly (Wide): linear and circular
Pattern of features and bodies, seeded from a Design tree or Parts row,
Mirror, Move, Datum planes. Assembly: Insert, New part inline, Ground, Joint
(Rigid, Revolute, Slider, limits), dragging held parts, Move, Move to own
document, deleting parts and joints, the Parts and Joints panels.

Design tree, history, Undo and Esc (Wide): a part of five or more steps, roll
back by the marker and by the menu, insert while rolled back, reorder by drag,
suppress and unsuppress, rename, edit, delete with and without users. Undo and
Redo by keys and buttons, in and out of drafts and sketches, reading each tip.
Esc in every dialog and state against the Esc ladder of the spec.

Projects page, documents, tabs and Export (Wide): collections, projects,
folders, parts and assemblies, creating and renaming from every place a user
would try, moving rows by drag, deleting, search, recent documents, tabs,
the title box menu, Undo of a rename, Export to STEP, STL, 3MF and OBJ (files
written and named well).

Section, Measure and the view (Wide): a part with an inner pocket, Section on
every origin plane, datums and faces, offsets, several at once, hide, edit,
delete, Accept, Cancel, Esc. Measure faces, edges, points and distances, also
after a section. View menu, view cube clicks and drags, Fit, perspective and
orthographic.

Phone and tablet (390 x 844, 844 x 390, 820 x 1180, fingers only): a part with
typed sketch sizes, editing placed values by tap, extrude, fillet, the drawer,
two-finger undo and redo after several kinds of change, bottom and side sheets,
the tool gallery, the document switcher. Check every tap does what one tap
should.

## Persona blocks

Real parts (Wide, mouse): for each of two parts, write the plan first (steps
and real sizes), at least 12 steps with curved faces, a wall under 1 mm, a
revolve, a cut through a curved wall, fillets and chamfers on curved edges, a
pattern and a sketch that projects model edges. Build through the real UI
(clicks on faces and edges, dialog fields, the suggestion bar), a shot after
every step. Then change three early dimensions or parameters and check the
later steps follow, edit an early sketch, suppress and unsuppress a step, undo
and redo across a step, roll back and add a step in the middle. Export the
project at the end. Count the steps that worked without trouble.

Assembly builder: model three parts that fit together (a plate and pins for
its holes, say), insert them into an Assembly, ground one, join the others with
joints of different kinds and limits, drag them, then repeat the placing and
joining at Phone and tablet sizes with fingers.

Edit and recover: on two finished parts, reorder, suppress, delete steps with
users, rename steps and parameters, undo and redo across all of it, quit with
drafts open in two documents and relaunch, and check every warning names what
broke and offers a way back.
