# Rebuilding the model: step reuse and background builds

Scope: how a Part's model is rebuilt after a change. Which steps a change
replays, which changes replay nothing, and how a slow build stays off the
thread that draws and takes input.

Builds on: the model cache (`crates/model-cache`), which keeps the built
model of every part and assembly of a project until the data its build read
changes, and the design walk (`PersistentData::build_*`), which replays the
steps in order.

## What the user sees

- Typing into an open step dialog, dragging its handle or picking into its
  fields replays only the draft step: the steps before it come from the last
  build. Editing step k of n replays steps k to n once the edit is finished,
  never steps 1 to k-1.
- Switching the sketch tool, selecting, hovering, changing the active pick
  field and every other change of the session that the build does not read
  rebuilds nothing.
- A build that takes longer than about a frame (16 ms) continues in the
  background. The view keeps showing the model it showed until the new one
  is ready, then swaps it in. A faster build shows at once, so small parts
  behave as before.
- While a background build runs, everything in the view reads the model on
  screen: clicks and the pick list pick what is drawn, the green and red
  preview, Section caps and Measure show and measure what is drawn, and
  handles sit on what is drawn. The dialog and the Design tree follow the
  session at once (a typed value shows in its field right away), and the
  step errors shown are those of the model on screen.
- Changes made while a build runs never queue up: when the build lands and
  the session moved on, one more build starts for the newest state, and the
  intermediate states are never built.
- While the build of a draft runs, the last build of that draft stands in.
  After Finish or Cancel, and on opening a draft, the model last built to
  the end stands in, so a closed draft's preview never shows again.
- A dialog or typed value that frames the scene frames it once the new model
  lands, against that model.
- A background build that fails unexpectedly keeps the model on screen and
  shows a notice at the bottom: "Building this change failed, so the view
  shows the model from before it." The same state never builds again, and
  the next change builds as usual.
- Opening a document still builds its model before showing it, as today.

Like Fusion 360, an edit recomputes only from the edited feature on. Unlike
Fusion, CADara shows no progress hint for a long build yet.

## What is stored

Nothing new is saved. Both caches live in memory for the session:
- After each step of the last walk of a part, the walk keeps its state (the
  body, topological names, sketch results, datum frames, errors) together
  with the step as the walk read it, its parameters already applied. The
  next walk starts after the longest run of leading steps that read the same,
  and replaces what follows. A step whose result depends on more than its own
  inputs records that too: an imported STEP file it read (held or missing),
  the suppressed steps of the part and, for a body numbered by the walk, the
  part numbers stored on later steps.
- The model cache keeps a part's session model while the parts of the session
  the walk reads stay the same: the open draft's step, where it sits and
  whether it is previewed, the rollback bar, the hidden parts and whether a
  handle is being dragged.

## Background builds

- Native builds run on their own thread. The web build has none and builds
  synchronously, as today, behind the same interface.
- One build runs per part and kind (to the end, or as the session shows it)
  at a time. Asking for a newer state while it runs notes that state, and
  the build starts again for it once it lands.
- The first caller asking for a new state waits up to 16 ms for it, later
  callers for the same state take the model on screen at once.
- A build prepares the triangulation of its model and its preview on its
  own thread before anyone can take it, so drawing only reads the triangles.
- Builds never write into shapes another thread may read. Booleans run
  without writing p-curves or tolerances into their arguments, a walk that
  applies steps after the ones it takes from the last walk starts from a
  copy of their shapes, and only one walk of a part and the triangulation of
  its result run at a time. Thumbnails mesh a copy of the model, like export.

## Left out

- Progress or a busy hint while a background build runs.
- Cancelling a running build when the state it builds is already stale. It
  finishes and is shown.
- Background builds on the web (needs threads in the browser build).
- Reusing steps of other walks than the last one of each part, for example
  when two tabs show the same part at different rollback positions.
- Assemblies rebuild on every session change, as today, but build in the
  background like parts.
- Meshing itself stays on the drawing thread. Only the triangulation is
  prepared in the background.
