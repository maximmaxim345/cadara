# Rebuilding the model: step reuse and background builds

Scope: how a Part's model is rebuilt after a change. Which steps a change
replays, which changes replay nothing, and how a slow build stays off the
thread that draws and takes input.

Builds on: the model cache (`crates/model-cache`), which keeps the built
model of every part and assembly of a project until the data its build read
changes, and the design walk (`PersistentData::build_*`), which replays the
steps in order. `docs/specs/pending-nodes.md` covers the mesh, the Web
Worker and stopping a build.

## What the user sees

- Typing into an open step dialog, dragging its handle or picking into its
  fields replays only the draft step: the steps before it come from the last
  build. Editing step k of n replays steps k to n once the edit is finished,
  never steps 1 to k-1.
- Switching the sketch tool, selecting, hovering, changing the active pick
  field and every other change of the session that the build does not read
  rebuilds nothing.
- Renaming a step or a body replays nothing. Only where an error, a warning
  or an info line of a step names it do that step and those after it replay,
  so the line has the new name. Renaming a parameter replays no step either,
  unless an error quotes it, and neither does typing an expression in other
  words with the same value.
- Natively, a build that takes longer than about a frame (16 ms) continues
  in the background. The view keeps showing the model it showed until the
  new one is ready, then swaps it in. A faster build shows at once, so small
  parts behave as before. On the web every build runs in a Web Worker.
- While a background build runs, everything in the view reads the model on
  screen: clicks and the pick list pick what is drawn, the green and red
  preview, Section caps and Measure show and measure what is drawn, and
  handles sit on what is drawn. The dialog and the Design tree follow the
  session at once (a typed value shows in its field right away).
- The errors, warnings and info lines of the steps are those of the last
  model that landed. They change as soon as a build lands, also while the
  view still draws the model before it because the new one's mesh is made
  (`docs/specs/pending-nodes.md`).
- Changes made while a build runs never queue up: when the build lands and
  the session moved on, one more build starts for the newest state, and the
  intermediate states are never built.
- While the build of a draft runs, the last build of that draft stands in.
  After Finish or Cancel, and on opening a draft, the model last built to
  the end stands in, so a closed draft's preview never shows again. Cancel
  drops the draft's running build, so the next change builds at once.
- Accept of an Extrude with To next needs the side its build finds, so one
  pressed while that build runs closes the dialog when it lands. A change of
  the draft before that keeps the dialog open.
- A dialog or typed value that frames the scene frames it once the new model
  lands, against that model.
- A background build that fails unexpectedly keeps the model on screen and
  shows a notice at the bottom: "Building this change failed, so the view
  shows the model from before it." The same state never builds again, and
  the next change builds as usual. After a failure or a stop outside a step,
  changing a part an assembly places lets it build again, even when it places
  that part through another assembly.
- On the web a worker that dies while it builds, or that the kernel leaves
  without memory (`web.md`, "Out of memory"), is replaced, and the new one
  runs the build again (`pending-nodes.md`, "Stopping a build"). When it
  died before it named a step or after the last one, such as while it
  meshed, the build counts as failed unexpectedly.
- The first build of a document runs in the background too: natively after
  0.1 s, on the web at once, an empty model standing in until it lands.
- A build running longer than 0.3 s names itself in a notice at the bottom,
  and from 2 s on offers Stop (`docs/specs/pending-nodes.md`, "Stopping a
  build"). While the mesh of the model it made takes longer than 0.3 s, the
  notice says "Drawing the new model". While editing in place, progress,
  Stop and failure notices follow the part with its instance overrides.

Like Fusion 360, an edit recomputes only from the edited feature on.

## What is stored

Nothing new is saved. Both caches live in memory for the session:
- After each step of the last walk of a part, the walk keeps its state (the
  body, topological names, sketch results, datum frames, errors) together
  with the step as the walk read it, its parameters already applied. The
  next walk starts after the longest run of leading steps that read the same,
  and replaces what follows. A step whose result depends on more than its own
  inputs records that too: an imported STEP file it read (held or missing),
  the suppressed steps of the part and, for a body numbered by the walk, the
  part numbers stored on later steps. For a picked piece it also records
  which steps named by its faces still follow the pick. Deleting a Split
  that moved past the pick brings back the warning about the whole body,
  even when another build of the part is still running.
- The model cache keeps a part's session model while the parts of the session
  the walk reads stay the same: the open draft's step, where it sits and
  whether it is previewed, the rollback bar, the hidden parts and whether a
  handle is being dragged.

## Background builds

- Native builds run on their own thread. On the web they run in a Web
  Worker (`docs/specs/pending-nodes.md`).
- One build runs per part and kind (to the end, or as the session shows it)
  at a time. Asking for a newer state while it runs notes that state, and
  the build starts again for it once it lands.
- Natively the first caller asking for a new state waits up to 16 ms for it
  (0.1 s for the first model of a part), later callers for the same state take
  the model on screen at once. The page never waits for the worker.
- Drawing never builds or waits for a build: it reads the model on screen or
  the model last built, and a debug build asserts that (`NoBuildsHere`). On
  the web nothing on the page walks while the worker runs. Export reads
  the models built away too, natively after waiting up to 1 s for one
  (`ModelCache::built_soon`), and refuses a model not built yet ("The
  model is still building. Export again once it shows.").
- Natively an assembly's build starts the builds of the parts and
  assemblies it places that no earlier build left, at most one thread per
  core, before it places them, so their builds run at once. Stop ends
  them with it, except one another build waits for
  (`docs/specs/pending-nodes.md`, "Stopping a build").
- Every part's build, native, in the web worker or on the page, prepares
  the triangulation of its model and its preview on the thread that built
  it before anyone can take it, and an assembly uses those of its parts, so
  drawing only reads the triangles. A face the mesher can't
  mesh at the drawing's deflection is left out of the drawing, and no later
  mesh of that shape at that deflection or a coarser one tries it again.
- The triangles of a model stay within 0.01 mm of it, except on very large
  round shapes, whose number of triangles is bounded so that time and memory
  are (`Shape::triangulate_bounded`, `crates/occara/cpp/bounded_mesh.cpp`).
  The rule reads no clock and no memory. A face that already has triangles
  keeps them and still counts, so a part built step by step can show others
  than the same part after opening it. Nothing saved names a triangle:
  - An edge with more than 5,000 points gets a deflection that grows with the
    square of their number. A full circle reaches it at a radius of 25 m.
  - Where the kernel would make more than about 300,000 triangles for all faces
    of a shape that curve both ways or along a spline, the faces that need the
    most get rows of points instead, as far apart each way as the face curves
    that way. Triangles still far from the surface, as beside the straight
    edges of a twisted loft, are split until none is or the face has about a
    quarter more. The rows stray no farther than the kernel's triangles, about
    0.01 mm and up to 0.03 mm on a twisted loft. The other faces keep the
    triangles they had. 0.8 m of round wire or a ball of 0.6 m reaches it.
  - Where these rows take more than about 300,000 triangles as well, the
    deflection of these faces grows until they don't. A fillet of 2 m around a
    part 40 m wide ends up at about 0.1 mm each way.
  - What only reads the triangles (the view, picking, Section, thumbnails,
    drawings, the overlaps Interference shows, the layout of a 3D print) reads
    the bounded ones. Files of an export mesh a copy at their own density, and
    the checks a step makes on what it built mesh at 0.01 mm, both without a
    bound.
- Builds never write into shapes another thread may read. A walk that
  applies steps after the ones it takes from the last walk starts from a
  copy of their shapes, so its Booleans only change shapes of its own.
  Thumbnails read the triangles a build prepared, and mesh a copy of
  a model without them, like export.
- Several builds of one part can run at once, for example the committed part
  and an open draft of a late step. One of them keeps its steps for the next
  walk. The others take copies of the steps they share with the last walk, or
  with the running one, and wait for it while it walks steps they need too.
  When it is past those steps, they wait at most as long as the steps took and
  then walk them themselves. Meanwhile the notice names the step the running
  build is on, and Stop leaves that one out. So a draft opened while the part
  still builds shows soon after the build reached its step, and typing into a
  draft never replays the steps before it because another build of the part
  runs.

## Left out

- Cancelling a running build when the state it builds is already stale. It
  finishes and is shown. Only Cancel of a draft, Stop and, natively,
  leaving History (`history.md` section 4) end one.
- Reusing steps of other walks than the last and the running one of each
  part, for example when two tabs show the same part at different rollback
  positions.
- Assemblies rebuild on every session change, as before, but build in the
  background like parts.
