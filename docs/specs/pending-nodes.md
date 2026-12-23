# Pending values: computing away from the drawing thread

Scope: values in the viewport's compute graph that take long to compute,
how they compute on another thread while the view keeps drawing what it
has, how the web build gets the same through a Web Worker, and how a build
that never ends is stopped.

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
  draws until the new one is ready. On the web the page itself puts the
  meshes of an assembly's parts into place, in the frame that shows them.
- A dialog or typed value that frames the scene waits until the drawn mesh
  belongs to the model of the session on screen, then frames against it.
- A value with nothing to stand in for it computes where it is asked.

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
  tests run without a spawner.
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
- Asking: `ComputationCache::pending()` says whether any node of the graph
  still has work under way. The viewport passes it up
  (`ViewportState::pending`), and the debug driver waits for it like it
  waits for model builds.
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
- A worker that fails to start leaves the builds of its project to the
  page from then on. The page triangulates each model before the view
  takes it and meshes it when the view asks. A worker that dies, or whose
  reply can't be read, is replaced by a new one (see "Stopping a build").
- Thumbnails build in the worker too, the page only rasterizes them.
- Export writes only models the worker built, and natively only models a
  build thread built, waiting up to 1 s for one. While the model it exports
  still builds it makes no file and says "The model is still building.
  Export again once it shows.", and for a model that failed "The model
  failed to build."
- A page that doesn't name the script the worker loads builds on the page.
  The single-file bundle names a Blob URL of the glue it carries.

How it works:
- The page compiles the wasm once and posts the compiled module to the
  worker, which instantiates it without downloading anything. Nothing needs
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
  on that view, else takes the one from the reply. It also keeps its own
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
  page takes its own.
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
  change." In History it says "Stop keeps the point on screen."
- Another notice, such as "Press Cancel to discard the changes", shows
  above the build notice for its time (`App::notice`).
- Stop ends the build and builds again without the step it walked or waited for, which
  fails with "Building this step took too long, so it was stopped. It
  builds again once it or a step before it changes." The steps after it
  build on the model before it. The document, an open draft and its undo
  history stay as they were (`Halt`). On the web Stop ends the worker and
  starts a new one, or shows the model from before the change when the worker
  is done and only its parts still come in.
- In History (`history.md` section 5) Stop leaves out no step: the build
  of the selected point fails as a whole and the model on screen stays.
- A change made while a build runs waits for it, so after an undo the
  notice still names the step the running build walks until it ends or
  is stopped.
- The step stays left out while it and every step before it read the
  same, until the project closes: a rename, a suppress and unsuppress of
  the step, Accept of a draft that left it alone, reopening the tab and an
  undo or redo back to that state keep it out. Changing a value of the
  step or of a step before it, a parameter they read, or suppressing,
  adding or deleting a step before it builds it again. A build stopped
  while neither it nor a build it waits for walks a step (while it meshes)
  fails until its data changes, with the notice of a failed build.
- Cancel of a draft whose build runs ends that build too (on the web it
  replaces the worker), so the next change builds at once and the notice
  never names a step of a closed draft.
- On the web a build whose worker dies (a trap, out of memory) runs again
  on a new worker. A step the worker died in twice fails
  (`Halt::Crashed`) with "This step crashed the modeling kernel, so it was
  stopped. It builds again once it
  or a step before it changes."
- A first build runs away from the page too (natively after 0.1 s, an empty
  model standing in), so a document whose saved
  steps never finish building opens, shows the notice and can be stopped.
  Until its model lands, the Parts panel and the tip of a greyed Export
  say "The model is building".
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
  still ends the app, which the draft recovery file and `draft.opening`
  recover from. Quitting skips the kernel's static teardown while such a
  thread runs, since tearing down what it still uses would crash. Running
  the kernel in a child process would avoid these costs, at the price of
  sending every model between processes as the web does.

## Left out

- Interrupting work that already runs when a newer state arrives. Meshing
  is one short pass, and the model cache already skips intermediate states.
- Background values outside the viewport's compute graph.
- Sending only the changed section of a data to the worker, and one worker
  shared by all open projects.
- Moving the page's kernel reads to data the worker sends, so the page
  build could drop the kernel.
- Saving which steps were stopped.
- Stopping a build while no document tab shows, such as a thumbnail on the
  Projects page that never finishes. On the web it holds the worker until
  a tab whose build waits behind it offers Stop.
