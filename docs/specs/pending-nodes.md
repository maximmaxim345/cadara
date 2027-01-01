# Pending values: computing away from the drawing thread

Scope: values in the viewport's compute graph that take long to compute,
how they compute on another thread while the view keeps drawing what it
has, how the web build gets the same through a Web Worker, how a build
that never ends is stopped, and what the next start does after the app
closed in the middle of one.

Builds on: `docs/specs/background-rebuild.md`, which builds a part's model
on its own thread inside the model cache (`crates/model-cache`) while the
last model stands in.

## What the user sees

- While a new value computes, the view keeps drawing the value it has.
  Orbit, pan, zoom, the view cube, hover and picks keep working on what is
  drawn. The new value replaces it in one frame once it lands.
- What is drawn is always one model with its own mesh: picks, the pick
  list, handles, Section caps and Measure read the model the drawn mesh
  was made from, never a newer model whose mesh is not ready yet.
- The mesh of a model that just landed is made on another thread too
  (natively on a build thread, on the web in the worker that built it), so
  the frame that shows a new model never waits for its mesh. The old mesh
  draws until the new one is ready.
- The errors, warnings and info lines of the steps follow the model that
  landed last, not the drawn one, so an error goes as soon as its fix is
  built.
- While that mesh takes longer than 0.3 s, the notice at the bottom that
  names builds says "Drawing the new model", and counts the seconds from
  2 s on ("Drawing the new model, 4 s"). It offers no Stop, since the
  build is done. A build that starts meanwhile takes the notice over. On
  the web the mesh of a part is part of the build, and the page itself puts
  the meshes of an assembly's parts into place, in the frame that shows them.
- The regions of sketches are found on another thread as well. Until those
  of a changed sketch are found, the fills it had follow their curves: a
  corner where two curves cross moves with the crossing, and a piece of a
  curve that only got longer stays where it is. A fill whose curves no
  longer enclose it the way they did, like a plate whose hole grew past its
  edge, is left out until the new regions are found. Hover highlights no
  region meanwhile, and a resting mouse highlights the one under it once
  it is found, while nothing lights up where a finger was lifted. A click
  finds the regions at once, so it picks from the
  sketch as it is, and a tool takes its regions from the sketch as it is
  too, never from an older one.
- A dialog or typed value that frames the scene waits until the drawn mesh
  belongs to the model of the session on screen, then frames against it.
- A value with nothing to stand in for it computes where it is asked. So
  does the mesh of an Assembly whose tab was off screen for more than a
  minute, which lets its mesh go meanwhile: the first frame places the
  meshes of its parts again, and the camera and selection are as they were.
  The regions of the sketches of a document just opened need no stand-in,
  they can be hovered once they are found. A reference image is the other
  exception: its outline stands in while its file decodes
  (`reference-images.md`).

Like Fusion 360, the old geometry stays on screen and stays navigable while
the new one computes.

## Background outputs in the compute graph

A node that is not done yet still outputs its result from the previous run,
marked stale, so dependents keep working with it and replace it once the
new one lands.

A node opts in by returning `computegraph::Background<T>` instead of `T`.
The macro gives the port the type `T`, so dependents take `&T` as before
and need no change:

```rust
#[node(MeshingNode)]
fn run(&self, model: &SharedModel) -> Background<RichMesh> {
    let model = model.clone();
    Background::new(move || rich_mesh(&model))
}
```

`run` itself stays cheap: it only captures what the work needs (cheap
clones, mostly `Arc`s) into a closure that is `Send + 'static`.

- Running: when the node has to run (it changed, or an input changed), the
  executor calls `run` and hands the closure to the `Spawn` of the
  `ComputationContext` (`ComputationContext::set_spawner`). Dependents read
  the node's last output meanwhile: it stands in, stale.
- Nothing to stand in: on the node's first run, with no cache, or with no
  spawner, the closure runs right there and the node behaves like any other.
  So does a node computed as the output a compute returns, since the
  compute hands its value back instead of keeping it. The web build and the
  tests run without a spawner. A node that names a stand-in with
  `Background::or` outputs that on its first run with a cache and a
  spawner, so opening a document never waits for its sketch regions.
- Landing: the closure's result goes into a slot the cache holds for the
  node, and the spawner wakes the host once the closure returns. The next
  compute takes the result as the node's output, compares it with the last
  one like any cached output, and recomputes only the dependents of a
  changed value. A change stays visible to every dependent until it runs,
  also when the compute that took the result was for another output of the
  same cache: each output carries a generation that changes with its value,
  and each node keeps the generations it last ran with.
- Stale work: while a run is under way, a newer run waits as the next one.
  A still newer one replaces it, so the intermediate states are never
  computed. When the running one lands, its result stands in (it is newer
  than the one drawn) and the waiting run starts. Work that already runs is
  not interrupted.
- Failing: a node marked with `?` may return `Background<Result<T, E>>`. A
  failed result lands like any other, and computing what needs the node
  returns its error. The failure stands in while newer work runs, and the
  failed work runs again only once the node or an input changes.
- Asking: `ComputationCache::pending()` says whether any node of the graph
  still has work under way, and `pending_since()` when the longest running
  of it started, which the notice of a new model counts from. The viewport
  passes both up (`ViewportState::pending` and `pending_since`) and tells
  the app when the view begins or ends waiting, and the debug driver waits
  for it like it waits for model builds.
- Dependents that need to know whether they read a stand-in compare it with
  its source. The modeling viewport does that for framing: the drawn mesh
  is current when the model it was made from is the model node's output and
  that model is settled.
- One node runs one closure at a time, so a background node never races
  with itself. Different nodes may run at once on the spawner's threads.
- Thread safety: `ComputeGraph` and `ComputationCache` stay `Send + Sync`,
  and `Background` is `Send`.

### Model builds stay in the model cache

The model cache keeps its own background builds and the compute graph wraps
them: `ModelNode` keeps asking `ModelCache::shown_tracked`, which hands it
the stand-in model while the build runs. The builds don't move into the
compute graph because the cache is shared by every tab, instance, thumbnail
and export of a project and by the workspace outside the viewport (tool
fits, picks, the Design tree), and checks its entries by what their build
read. A compute graph cache is per viewport and checks by input equality,
so it would build a part once per reader and lose the walk reuse.
Both use the same threads and the same wake: the app's spawner
(`crates/workspace-kit/src/background.rs`) runs model builds and background nodes and
wakes the app once either lands.

## Builds in a Web Worker

What the user sees on the web:
- Every build runs in a Web Worker, also the first model of a part or
  assembly, for which an empty model shows until it lands. The view keeps
  the model on screen meanwhile and orbit, pan, zoom, hover and picks keep
  working on it. The page never waits for the worker.
- A build that fails in the worker shows the same notice as a native
  background build that fails, and the next change starts a new worker.
- Each open project has its own worker, holding its own copy of the
  kernel and the project, started with the first build it sends. A
  worker ends when its project closes.
- The regions of sketches are found on the page, only for sketches whose
  curves changed.
- A worker that fails to start leaves the builds of its project to the
  page from then on, and a banner asks to reload the page (`web.md`,
  "Upgrades and other tabs"). The page triangulates each model before the view
  takes it and meshes it when the view asks. A worker that dies, or whose
  reply can't be read, is replaced by a new one (see "Stopping a build").
- Thumbnails build in the worker too, the page only rasterizes them.
- Export writes only models the worker built, and natively only models a
  build thread built, waiting up to 1 s for one. While the model it exports
  still builds it makes no file and says "The model is still building.
  Export again once it shows.", and for a model that failed "The model
  failed to build."
- A page that doesn't name the script the worker loads builds on the page.

How it works:
- The page compiles the wasm once and posts the compiled module to the
  worker, which instantiates it without downloading anything. The JavaScript
  glue of the program comes from the copy the page read at its start, a Blob
  URL, in the one file build a data URL (`cadaraGlue`). Nothing needs
  `SharedArrayBuffer` or cross-origin isolation, so a plain static host
  works.
- The worker keeps a replica of the project view. With each build request
  the page sends what changed since the view it sent last: the whole data
  of every part or assembly any section of which changed (persistent,
  user, session, shared), the documents and folders when they changed, the
  data that is gone and the attachments the worker lacks. The worker
  applies them and builds on the result with its own model cache, so
  step reuse works there as natively.
- Validity: the worker returns, with each built entry, the record of what
  the build read (the documents, data and data sections, as the project
  crate records them for every cached build) and the reads the model cache
  repeats for its callers. The page keeps the entry against the view it
  sent the request for. That view and the replica the worker built on hold
  the same data in everything the record names (numbers cross exactly), so
  checking the record between that page view and a later one answers as if
  the page had built it. An assembly's reply carries the entries of the
  parts it placed too. The page keeps its own entry of a part still valid
  on that view and built with the same steps left out by a Stop or a crash,
  else takes the one from the reply, and the assembly places what the page
  keeps. It also keeps its own
  entry when that holds on the view asked for last, so an undo while the
  worker builds stays undone, as in a native background build.
- A built model crosses as bytes: every shape it holds (bodies, preview,
  named subshapes) as the children of one `BinTools` compound per message
  with its triangles and the deflection they were made at, so subshapes
  shared within a message stay shared and no face is meshed again, the rest
  as JSON naming each shape by its index. A source placed twice crosses once.
- An assembly crosses as the list of what it places and where, without a
  shape, names or a mesh of its own. The page makes its shape and names
  from those of its parts, as the build did.
- A model crosses once while both sides keep it. Each model gets one id when
  it first crosses, and each request lists the ids of the models the page's
  entries hold. The answer names those the worker still knows too by id and
  sends every other whole. So a drag, a move, a hidden part or a joint sends
  placements only, an edited part is the only one sent, and nothing has to
  be asked for twice: what the page let go is missing from its next list,
  and a new worker knows none of the ids. The page keeps the models it
  listed until the answer landed or failed. When a model comes whole though
  the page has it, such as from the second of two requests sent at once, the
  page takes its own. It also keeps its own where a new worker built the same
  part or assembly again.
- Each part that crosses whole ends a message. What the page has already and
  the assemblies go along with the next one, so an import is answered by a
  message per part and a drag by one. The page takes in messages for 8 ms per
  frame, at least one, and with each the mesh of its part where an assembly
  shows it. The longest stop is a large part, whose shape and mesh are read in
  one go, 0.6 s of processor time in a 49 MB file of 54 parts on a busy
  computer. A hidden page draws no frames and takes them all at once.
- Nothing of an answer shows and no entry is kept before its last message. A
  Stop, a closed tab or a worker that dies in between drops what came, and a
  worker that already sent all of the answer goes on to the next request. When
  it dies then, the build is sent to the new one again.
- The worker triangulates each part it builds, and the page reads the
  triangles off its shape, moves them into place in each assembly and copies
  the parts that did not move from the mesh it showed before, as a native
  build does. A placed assembly is a mesh made of its parts' meshes, so a
  move inside it reads none of them again. Only a part asked for itself comes
  with the mesh its own tab and thumbnail show.
- The page never walks while its worker runs: it reads the models the
  worker sent (`ModelCache::built_soon`, `ModelCache::shown_soon`), and
  keeps the kernel only for reads of those models that answer in the same
  frame: model edges and vertices projected for snapping, face frames,
  axis lines, Measure, joint snaps and export.

## Stopping a build

What the user sees:
- While the build of the tab on screen runs longer than 0.3 s, a notice at
  the bottom (`build_notice.rs`) names the step it walks or waits for ("Building Shell 1"), in an
  Assembly with its part ("Building Shell 1 in Bracket"), or says
  "Building the model" outside a walk. On the web it says "Loading part 12 of
  54" while the parts of an Assembly come in. From 2 s on it counts the seconds
  ("Building Shell 1, 4 s"), offers Stop (`msg build:stop`,
  `ModelCache::stop`), and says on a second line what
  Stop does: "Stop leaves this step out until it or a step before it
  changes.", or outside a walk "Stop shows the model from before this
  change.", or while the first model of the document builds "Stop leaves the view
  empty until the next change." In History it says "Stop keeps the point on screen.", in the
  review of a merge "Stop keeps the model on screen."
- Another notice, such as "Press Cancel to discard the changes", shows
  above the build notice for its time (`App::notice`).
- Stop ends the build and builds again without the step it walked or waited for, which
  fails with "This step was stopped and left out.
  Change a value in this step or an earlier one to try again." The steps after it
  build on the model before it. The document, an open draft and its undo
  history stay as they were (`Halt`). On the web Stop ends the worker and
  starts a new one, or shows the model from before the change when the worker
  is done and only its parts still come in.
- In History (`history.md` section 5) Stop leaves out no step: the build
  of the selected point fails as a whole and the model on screen stays.
- A change made while a build runs waits for it, so after an undo the
  notice still names the step the running build walks until it ends or
  is stopped. A change waiting while the page loads the parts of a finished
  build starts as soon as Stop discards those parts.
- The step stays left out while it and every step before it read the
  same, until the project closes: a rename, a suppress and unsuppress of
  the step, Accept of a draft that left it alone, reopening the tab and an
  undo or redo back to that state keep it out. Changing a value of the
  step or of a step before it, a parameter they read, or suppressing,
  adding or deleting a step before it builds it again. A build stopped
  while neither it nor a build it waits for walks a step (while it meshes)
  fails until its data changes, with the notice of a failed build.
- Cancel ends the draft build, including previews with instance overrides.
  On the web it replaces the worker once. The next change builds at once and the notice
  never names a step of a closed draft.
- On the web a build whose worker dies (a trap, out of memory) runs again
  on a new worker. A step the worker died in twice fails
  (`Halt::Crashed`) with "Hinagata couldn't build this step after two tries and left it out.
  Change a value in this step or an earlier one to try again."
- A first build runs away from the page too (natively after 0.1 s, an empty
  model standing in), so a document whose saved
  steps never finish building opens, shows the notice and can be stopped.
  Until its model lands, the Parts panel of a Part and the tip of a greyed
  Export say "The model is building", in an Assembly also while its parts
  get their first body. There a greyed Move and the Interference panel say
  it too (`assembly.md`, `interference.md`).
- On macOS and Linux, quitting while a stopped build still runs in the
  kernel ends the app at once, after it wrote what it keeps.

How it works:
- Each walk names the step it starts to its build
  (`ProjectInputs::walking`), with a hash of the resolved operation and
  expressions of the step and of the steps it applied before it
  (`WalkedStep`), and asks whether to leave a step out
  (`ProjectInputs::halted`). The model cache keeps the halted steps of its
  project and sends them with every request to the worker.
- Natively the build's thread notes the step in its running entry, and only
  while its claim is the current one. Stop lets go of the build's claim,
  drops the walk caches a walk holds, and starts a fresh build on a new
  thread. The old thread runs on unseen until its kernel call returns, then
  finds its build replaced and keeps nothing. Cancel lets go of the claim
  of the draft's build the same way without leaving a step out
  (`ModelCache::drop_shown`).
- Stop ends the part builds an assembly's build started at once with it,
  except one another build waits for, which keeps building for that one.
  It names and leaves out the step walked longest by the builds it ends.
  Placements of the same part with different overrides each time their own step.
  When those walk no step, it names and leaves out the one walked longest
  by a build the stopped one waits for, a thumbnail's, another tab's or a
  kept one, and ends that build too, as it ends a Part's thumbnail build
  of the same data: it keeps nothing, a thumbnail made from it shows the
  step and a tab that showed it builds again without the step. The fresh
  build waits for the builds Stop did not end.
- On the web the worker posts each step it walks to the page under the
  request's id. Stop, a Cancel during a build and a reply that can't be
  read end the worker, start a new one and send every request still
  waiting again, with the whole project view.
- The cost natively: a stopped thread keeps a core busy and holds its
  memory until its kernel call returns, and it runs kernel code next to the
  new build. A stopped assembly's threads build no part after the ones they
  are in and start no threads, but another build Stop ends, a thumbnail's
  or another tab's, builds its remaining parts and keeps none of them. The kernel's fillet and offset code keeps a few file statics,
  counters only written or read for debug names, so builds at once race on
  them with no effect on shapes. A kernel crash (a segfault, an abort)
  still ends the app, which the draft recovery file, `draft.opening` and
  the section below recover from. Quitting skips the kernel's static
  teardown while such a thread runs, since tearing down what it still uses
  would crash. Running the kernel in a child process would avoid these
  costs, at the price of sending every model between processes as the web
  does.

## After the app closed during a build

A kernel crash ends the desktop app, and building the same step again would
end it again, already when the Projects page makes the thumbnail. So the
next start leaves that step out until the user asks for it.

What the user sees:
- The document has no thumbnail but its last one or the plain icon, and so
  has every assembly placing it. The Projects page builds neither. No
  thumbnail is made from a model without one of its steps, also after Stop.
  Build again makes those thumbnails anew, and a change does as always.
- Opening the document builds it without the step, as after Stop. The step
  is marked and its tip says "Hinagata closed while building this step, so
  it is left out. Press Build again to try it once more, or edit, suppress
  or delete the step."
- A notice where the one of a build shows says "Hinagata closed while building
  Fillet 1. It is left out. You can also edit, suppress or delete it.", with
  "Build again" (`msg build:again`, `ModelCache::build_again`). An Assembly
  names the part too ("Fillet 1 in Bracket"), so nobody has to open the
  part. Several steps share one notice and one press. A long name wraps
  before the button. In History, which is read only, the notice says only
  that the step is left out. Build again is unavailable until leaving History.
- A crash under an open dialog leaves its step out too: the dialog reopens
  from the recovery file, and picking the same again shows that sentence in
  it instead of crashing. Other values are tried again.
- Build again builds the steps once more while the model without them stands
  in. When that crashes the app too, the next start leaves them out again.
- The step stays left out over restarts until Build again. It builds without
  asking once it or a step before it changes, as after Stop, and an undo
  back to the old values leaves it out again.
- Every step being built when the app ended is left out, since nothing
  tells which one crashed: with several builds at once, a thumbnail's say,
  also steps that build well. Each document takes one press.
- A process killed during a build and a logout leave the step out as well.
  Closing the window does so only for a step that ran for 2 s, from when the
  notice offers Stop. A shorter one was no reason to close the app, nor was
  one only an assistant builds, which no notice shows.
- A stopped build (Stop, Cancel) is not noted any more, though its thread
  runs on. A crash of it ends the app and the step is tried again at the
  next start.

How it works:
- Each window notes the steps its builds are on in a file of its own,
  `.library/building/<process>-<time>.json`, made with its first build
  (`storage::building`, `builds.rs`). The file holds one line, a JSON array
  of the part id, step id and values hash (`PartStep`) of each running build.
  The model cache tells it before each step starts, and once the build ended,
  failed or was stopped (`model_cache::Notes`). The model is triangulated
  before its build ends, so a crash there names the last step, and one while
  a step looks up its picks names the step before it. Leaving out the wrong
  step doesn't help, so the app closes again, and each start leaves out one
  more step until it stays open.
- It is outside the project folder, so a rename, copy, export or deletion of
  a project never meets it and the saved format doesn't change.
- The window holds a lock on its file while it runs, and the system lets go
  of the lock however the process ends. A file that can be locked was left by
  a window that is gone, one that can't may belong to a running window and is
  no crash. A window never reads its own file as left. On a file system
  without locks no window notes anything, and a crash there leaves no step
  out.
- In a projects folder synced between two computers no lock reaches the other
  one. A project opened there leaves out what this one builds at that moment,
  until Build again.
- Opening a project reads the notes left over and hands their steps to its
  model cache as halted (`Halt::Closed`). A step matches only with the same
  resolved values, so an edited one builds. Build again removes the step from
  the notes.
- The line is written in one call without waiting for the disk, about 15 µs
  per step, so also the shortest builds are noted. A power cut can lose it. A
  note that can't be written logs a warning once, and builds run as without
  notes.
- The web build has no notes: there a crash ends only the worker, and a step
  that ends it twice is left out.
- Not covered: kernel calls outside a build, such as export writing a file or
  Measure, and an assembly's own work between its parts.

## Left out

- Interrupting work that already runs when a newer state arrives. Meshing
  is one pass of seconds at most (`background-rebuild.md`), which Stop lets
  go of and which then runs to its end, and the model cache already skips
  intermediate states.
- Background values outside the viewport's compute graph.
- Sending only the changed section of a data to the worker, and one worker
  shared by all open projects.
- Moving the page's kernel reads to data the worker sends, so the page
  build could drop the kernel.
- Saving which steps were stopped with Stop.
- Stopping a build while no document tab shows, such as a thumbnail on the
  Projects page that never finishes. On the web it holds the worker until
  a tab whose build waits behind it offers Stop.
