# Pending values: computing away from the drawing thread

Scope: values in the viewport's compute graph that take long to compute,
how they compute on another thread while the view keeps drawing what it
has, and how the web build gets the same through a Web Worker.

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
- Natively, the mesh of a model that just landed is made on another
  thread too, so the frame that shows a new model never waits for its
  mesh. The old mesh draws until the new one is ready.
- A dialog or typed value that frames the scene waits until the drawn mesh
  belongs to the model of the session on screen, then frames against it.
- Opening a document still shows its first mesh at once: a value with
  nothing to stand in for it computes where it is asked, as today.
- On the web nothing changes yet: everything still computes on the page's
  one thread. The plan below moves the walk into a Web Worker.

Like Fusion 360, the old geometry stays on screen and stays navigable while
the new one computes. Unlike Fusion, there is no progress hint yet.

## Background outputs in the compute graph

The owner's second idea, a node that is not done yet still outputs its
result from the previous run, marked stale, so dependents keep working
with it and replace it once the new one lands, is what this builds.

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
  compute hands its value back instead of keeping it.
  That is how the web build and the tests run today.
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
(`crates/cadara/src/builds.rs`) runs model builds and background nodes and
wakes the app once either lands.

## The web: measured

A spike (not on this branch) loaded the dev wasm build in a module Web
Worker as a second instance of the same file and walked the 29 step test
part (13 sketches, 13 extrudes, 2 fillets, a body pattern) there.

| | Firefox 160 | Chromium 152 |
|---|---|---|
| Compile the 132 MB dev wasm on the page, once | 253 ms | 42 ms |
| Instantiate the compiled module in the worker | 1 ms | 26 ms |
| Walk on the page (3 cold walks) | 254, 223, 211 ms | 322, 180, 167 ms |
| Walk in the worker (3 cold walks) | 201, 199, 203 ms | 170, 175, 172 ms |
| Triangulate, then mesh, in the worker | 35 + 23 ms | 29 + 17 ms |
| Longest page stall while the worker walks | 5 ms | 5 ms |
| Write the shape with triangles (`BinTools`) in the worker | 15 ms, 462 KB | 21 ms, 462 KB |
| Read it on the page, then mesh it (triangles reused) | 4 + 8 ms | 7.5 + 5.5 ms |
| Linear memory of each instance after the walks | 18.9 MB | 18.9 MB |

What this shows:
- The wasm build with OCCT runs in a Web Worker unchanged, once the start
  function skips the app where there is no window.
- It needs no `SharedArrayBuffer` and no cross-origin isolation (no COOP or
  COEP headers): the page compiles the module once and posts the
  `WebAssembly.Module` to the worker, which only instantiates it, and the
  results come back by `postMessage` with transferred buffers. A plain
  static host and the single-file bundle work (the worker script can come
  from a Blob URL). The download is the page's, there is no second one.
- The walk takes as long in the worker as on the page, and the page stays
  responsive meanwhile.
- Sending a model back costs about 20 to 30 ms on both sides together, a
  tenth of the walk, and the page reuses the sent triangles.
- A second instance costs its own memory: 19 MB here, growing with the
  model and the walk cache.
- Wasm threads with shared memory would need cross-origin isolation, a
  nightly build of the standard library with atomics and OCCT built with
  threads. Left out.

### What crosses

- Into the worker: the project log once when a project opens, then every
  change set the page applies, and the session and user parts the walk
  reads (draft, rollback bar, hidden parts, handle drag), and attachments
  (imported STEP files) once each. The worker keeps a replica of the
  project like the project crate's replicas for other users, and its own
  walk cache, so step reuse works there as it does natively.
- Out of the worker, per build: the model shape in `BinTools` form with its
  triangles, and every other shape of the built model (bodies, snapshots,
  preview, sketch regions and edges, named subshapes) as indices into that
  one shape, the same set a resumed walk copies today. Errors, warnings,
  sketch results, frames, bodies and images as their serde data.
  Optionally the mesh buffers as transferred `ArrayBuffer`s, so the page
  does not mesh at all.

### The owner's first idea: OCCT only in the worker

Running every kernel call in the worker, so the page never runs OCCT, is
the end state for the web, but not the first step. The page still calls
OCCT for reads that must answer in the same frame: model edges and
vertices projected into the active sketch for snapping on every hover,
face frames for sketches and datums, axis lines, Measure, joint snaps,
STEP export and the thumbnail mesh. Turning those into plain data the
worker sends with each model (projections per sketch, frames, edge
geometry) or into requests the worker answers (Measure, export) is a
separate change per reader. Until then the page keeps a read-only copy of
each landed model, which the spike shows costs about 12 ms and one model's
memory. Once no reader is left, the page build can drop OCCT and download
less.

## Plan

1. This branch, native: background outputs in `computegraph`, the mesh as
   a background node, one spawner and wake for builds and nodes, framing
   and the debug driver waiting for the drawn mesh.
2. Web: the worker as the build server of the model cache. occara reads and
   writes `BinTools`, the built model is sent with its shapes as indices,
   a worker backend of the model cache's `Background` sends build requests
   and lands their replies, and the worker keeps a project replica fed with
   change sets. Every walk then runs in the worker, also short ones, so
   the page never walks. The page keeps OCCT for reads.
3. Web, later: the readers of step 2 move to plain data or worker requests,
   and the page stops calling OCCT.
4. Native, later: the first build of a document no thumbnail built yet
   stands in with an empty model and a hint instead of blocking.

What stays synchronous: sketch solving and sketch drags (they answer in the
frame of the pointer move), the sketch overlay, picking on the drawn mesh,
tool fits, project changes and undo, and export natively.

## Builds in a Web Worker (plan step 2)

What the user sees on the web, like natively since the background builds:
- Every build runs in a Web Worker, also the first model of a part or
  assembly, for which an empty model shows until it lands. The view keeps
  the model on screen meanwhile and orbit, pan, zoom, hover and picks keep
  working on it. The page never waits for the worker, unlike native
  builds, which show a build done within 16 ms at once (a first build
  within 1 s).
- A build that fails in the worker shows the same notice as a native
  background build that fails, and the next change starts a new worker.
- Each open project has its own worker, holding its own copy of the
  kernel and the project, started with the first build it sends. A
  worker ends when its project closes.
- A worker that fails to start leaves the builds of its project to the
  page from then on. A worker that dies or fails on a build after it
  started is replaced by a new one (see "Stopping a build").
- Thumbnails build in the worker too, the page only rasterizes them.
- A page that doesn't name the script the worker loads builds on the page
  as before. The single-file bundle names a Blob URL of the glue it
  carries.

How it works:
- The page compiles the wasm once and posts the compiled module to the
  worker, which instantiates it without downloading anything.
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
  the same data in everything the record names (numbers cross exactly), so checking the record
  between that page view and a later one answers as if the page had built
  it. An assembly's reply carries the entries of the parts it placed too.
  The page keeps its own entry of a part still valid on that view, else
  takes the one from the reply. It also keeps its own entry when that holds
  on the view asked for last, so an undo while the worker builds stays
  undone, as in a native background build.
- A built model crosses as bytes: every shape it holds (bodies, preview,
  named subshapes, placed sources) as the children of one `BinTools`
  compound with its triangles, so shared subshapes stay shared, the rest
  as JSON naming each shape by its index. A source placed twice crosses
  once.
- The worker meshes each model it builds and sends the mesh along, which
  the view shows instead of meshing the model again. Thumbnails rasterize
  that mesh.

Left out of this step: sending only the changed section of a data, one
worker shared by all open projects, and the readers that keep the kernel
on the page (plan step 3). Export and Insert read the models the view
built already, so they build on the page only while the view shows the
data other than built (a step dialog open, the rollback bar moved, a body
or instance hidden) and for inserting a part not built yet.

## Measured on this branch

Native dev build on the 29 step part, driven by the debug driver. The
number is the longest single step on the drawing thread (an app update, a
viewport event or a frame) after the action, in ms. An orbit runs as a
right drag of 30 moves while the rebuild runs.

| Action | Before | After |
|---|---|---|
| Open the Fillet dialog | 37.9 | 18.9 |
| Fillet keystroke | 35.7 | 19.1 |
| Orbit during the fillet rebuild | 14.9 | 5.0 |
| Finish the edit of Extrude 1 (replays 28 steps, 126 to 175 ms) | 19.0 | 18.7 |
| Orbit during that replay | 17.1 | 6.9 |
| Open the document | 14.5 | 13.2 |
| Orbit, nothing building | 3.3 | 2.5 |

The rest of a keystroke's 19 ms is the model cache waiting up to 16 ms
for the new build before standing in. Opening the document still meshes
its first model where asked. Finishing a step spends its 19 ms in the app
update, not in the model or the mesh.

## Stopping a build

What the user sees:
- While the build of the tab on screen runs longer than 0.3 s, a notice at
  the bottom names the step it walks ("Building Shell 1"), or says
  "Building the model" outside a walk. From 2 s on it counts the seconds
  ("Building Shell 1, 4 s") and offers Stop.
- Stop ends the build and builds again without the step it walked, which
  fails with "Building this step took too long, so it was stopped. Change
  its values, or suppress it." The steps after it build on the model
  before it. The document, an open draft and its undo history stay as they
  were. On the web Stop ends the worker and starts a new one.
- A change made while a build runs waits for it, so after an undo the
  notice still names the step the running build walks until it ends or
  is stopped.
- The step stays left out while its values, with expressions evaluated,
  stay the same, also after an undo back to them, until the project
  closes. Changing a value of the step, or a parameter it reads, builds it
  again. A build stopped outside a walk (while it meshes) fails until its
  data changes, with the notice of a failed build.
- On the web a build whose worker dies (a trap, out of memory) runs again
  on a new worker. A step the worker died in twice fails with "This step
  crashed the modeling kernel, so it was stopped. Change its values, or
  suppress it."
- A first build runs away from the page too, so a document whose saved
  steps never finish building opens, shows the notice and can be stopped.

How it works:
- Each walk names the step it starts to its build
  (`ProjectInputs::walking`), with a hash of the step as resolved
  (`WalkedStep`), and asks whether to leave a step out
  (`ProjectInputs::halted`). The model cache keeps the halted steps of its
  project and sends them with every request to the worker.
- Natively the build's thread notes the step in its running entry. Stop
  lets go of the build's claim, drops the walk caches a walk holds, and
  starts a fresh build on a new thread. The old thread runs on unseen until
  its kernel call returns, then finds its build replaced and keeps nothing.
- On the web the worker posts each step it walks to the page under the
  request's id. Stop ends the worker, starts a new one and sends every
  request still waiting again, with the whole project view.
- The cost natively: a stopped thread keeps a core busy and holds its
  memory until its kernel call returns, it runs kernel code next to the
  new build, and a kernel crash (a segfault, an
  abort) still ends the app, which the draft recovery file and
  `draft.opening` recover from. Running the kernel in a child process
  would avoid all three, at the price of sending every model between processes
  as the web does.

## Left out

- Interrupting work that already runs when a newer state arrives. Meshing
  is one short pass, and the model cache already skips intermediate states.
- Background values outside the viewport's compute graph.
- Saving which steps were stopped.
- Stopping a build that runs where asked, such as export or Insert of a
  model the view hasn't built yet.
- Stopping a build while no document tab shows, such as a thumbnail on the
  Projects page that never finishes. On the web it holds the worker until
  a tab whose build waits behind it offers Stop.
