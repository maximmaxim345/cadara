# CADara architecture, as built

Describes what the code does, not what the specs planned. Every claim names
the file (and the type or function) that shows it. "Unverified" marks what
nobody checked in the source. Interaction behavior lives in `docs/specs/`,
and this document links there instead of repeating it.

Keeping it current: this document describes structure, flows, rules and
debts, not sizes, so it gives no counts of lines, fields, tests or call
sites. A change that moves a responsibility, adds a crate, a cache or a flow
between components, or settles one of the debts in section 5 updates it in
the same PR.

Debts in section 5 carry a label: user-visible (a user can hit it),
maintainer (costs or misleads whoever changes the code) or cosmetic.

Contents:

1. Overview and glossary
2. The life of an edit
3. The areas
4. Rules that hold everywhere
5. Debts and odd spots, ranked
6. Decisions
7. Recipes: what to read and touch for each kind of change

## 1. Overview

CADara is a Cargo workspace of Rust crates over OpenCASCADE, which `occara`
reaches through hand written C++ wrappers. The app crate `cadara` and the
workspaces it opens (`part-workspace`, `assembly-workspace` and
`drawing-workspace`, on `workspace-kit`) are the largest. The tests of `crates/occara/tests/`, `crates/replay-check/tests/`,
`crates/sync/tests/`, the import tests of `crates/model-io/tests/` and
`crates/view-lines/tests/platforms.rs` also run as `#[wasm_bindgen_test]` in
Node, those of `crates/web-check/tests/` in a browser.

| Crate | Owns |
|---|---|
| `cadara` | The app: shell, Projects page, tabs, the box with the settings of the app (`settings.rs`), the list of kinds, the autosave loop, import, debug driver, web glue |
| `design-commands` | Typed edits, references, input checks and optional JSON schemas for four editing guides |
| `design-tools` | Plan changes to sketches, Parts, Assemblies and Drawings, query geometry and measure models for a sheet without a window (section 7.6) |
| `desktop-mcp` | Local desktop transport and typed tool requests, and the separate `hinagata-mcp` stdio executable (section 3.15) |
| `workspace-kit` | What the shell and the workspaces share: the kinds of document and what the shell lends a workspace, the settings of the projects folder and reopening the drafts of its recovery file, background work, reading and comparing STEP files, Section, Measure and Interference, export, the pick list, the free part of the view, value boxes, the Parameters panel, undo notices, and what is wrong with a built model (`wrongs.rs`), which drawings, exports, the rows of placed assemblies and assistants all ask |
| `part-workspace` | The Part workspace: steps, sketches, the Design tree, the Parts and Parameters panels, the Material dialog |
| `assembly-workspace` | The Assembly workspace: inserting, moving and joining parts, the parts list and the Parts, Joints and Parameters panels |
| `drawing-workspace` | The Drawing workspace: views of parts and assemblies on a sheet of paper, the Sheets panel, its own view of the sheet |
| `modeling-module` | Part data: steps, the walk that builds them, topological names, sketches, drafts |
| `modeling-workspace` | The 3D view of parts and assemblies: view state, gestures, picking, camera, sketch interaction, rendering |
| `icara` | Widgets and the visual language on top of iced |
| `project` | The change log, views, undo, the saved format |
| `occara` | Safe Rust API over OpenCASCADE |
| `computegraph` (+ `computegraph_macros`) | Cached DAG of typed nodes, background node outputs |
| `assembly-module` | Assembly data: instances, joints, inline parts, the assembly build |
| `materials` | The material library of a project, a data without a document at a fixed id, the built in materials, the material of each body of a built model and the draft of a Material dialog, without a UI |
| `render-setup` | A document's render setup: its named views, the camera they share with the user data (`SavedView`) and the `ViewKind` trait a kind writes and recalls its view state through |
| `annotations` | A document's comments: threads pinned to a face, an edge, a placed part or the document, and the look-up of a pin in the finished model |
| `drawing-module` | Drawing data: sheets with their views, dimensions, notes and parts lists, and the tool with every edit of them (section 3.8) |
| `model-cache` | Built models shared by tabs, thumbnails and export, background and worker builds, assembly part quantities |
| `model-io` | STL, 3MF and OBJ export of solids, DXF export of flat faces, sketches, views and bent sheet laid flat, PDF and DXF of the sheets of a drawing with the font they are written in, the reading of DXF drawings, Measure's quantities, the documents a STEP or STL file imports as and the child process that reads STEP files, without a UI |
| `storage` | The projects root and its project folders on disk and in the browser's IndexedDB: folder layout, file access, project logs, autosave, `.hinagata` archives and the recovery file, without a UI |
| `merge-review` | What the review of a merge or a branch lists, grouped by document and worded, without a UI |
| `sync` | What peers of one project send each other: versions, entries, files by hash and unsaved values, without a transport or a UI |
| `model-mesh` | The mesh of a built model with its faces and edges named for picking, and the mesh cache, without a UI |
| `scene` | What a renderer draws of a shown model (source meshes, occurrences, a material slot per body, clip planes, the view) and the depth convention of the overlays, without a UI |
| `view-lines` | The visible and hidden lines of solids seen from a direction, without a UI |
| `sketch-solver` | Levenberg-Marquardt 2D constraint solver |
| `sketch-text` | The outlines of letters in the fonts a sketch text may have and in font files, and the files of the four built in fonts |
| `texts` (+ `texts_macros`, `text-catalog`) | The language in use and the texts the user sees, as functions made from the files in `texts/` while compiling (`docs/specs/texts.md`), without a UI |
| `wasm-libc` | The libc symbols C++ needs on `wasm32-unknown-unknown` |
| `viewport` | The plugin pipeline that turns compute graphs into an iced shader widget, and the recognizer that turns pointer input into gestures |
| `workspace` | The `Workspace` trait between shell and workspaces |
| `opencascade-sys` | Builds OpenCASCADE with CMake |
| `module` | The `Module` and `DataSection` traits, the draft engine both modules share |
| `project-info` | What a project says about itself, its description and tags: one data of a module of its own that belongs to no document |
| `modules` | `registry()` and `kinds()`: every module a project may hold data of and the kind the model cache builds it as, registered once, and the copy of a document into another project (`copying.rs`) |
| `replay-check` | Tests only: on every target the baseline projects replay as recorded natively and a printable screw fits its nut |
| `web-check` | Tests only: the app's shell runs in a browser |
| `shots` | Converts, compares and takes the screenshots of the debug driver, for agents and scripts (`docs/debug-driver.md`) |
| `signaling` | The service that introduces two devices of a session to each other: its messages, its rules and the program `cadara-signaling` (`docs/signaling.md`), without a UI |
| `joining` | How a guest proves itself to the host of a session and comes back: the code, what both sides do, step by step, and all the cryptography in `proof`, without a network or a UI |
| `connection` | Connects the devices of a session: to signaling services, natively also to hosts on the local network, and directly to each other over `WebRTC`, without a UI. Natively on a thread of its own, on the web through the browser |
| `session` | The live session of one project as its host or a guest runs it, over `connection` and `sync`, and the file each keeps of it in the project folder, without a UI |

Dependencies, read from every `Cargo.toml` (build dependencies and those of
one platform only dashed, dev dependencies left out). Nearly every crate also
depends on `texts`, which the diagram leaves out. `ci/check-layers.sh` fails
when an arrow is missing or left over:

```mermaid
flowchart TD
    cadara --> part-workspace
    cadara --> assembly-workspace
    cadara --> drawing-workspace
    cadara -. native only .-> design-tools
    cadara -. native only .-> desktop-mcp
    desktop-mcp -. native only .-> design-commands
    design-tools --> design-commands
    design-tools --> model-cache
    design-tools --> drawing-module
    design-tools --> assembly-module
    design-tools --> modeling-module
    design-tools --> materials
    design-tools --> model-io
    design-tools --> view-lines
    design-tools --> project
    design-tools --> module
    design-tools --> occara
    design-tools --> sketch-solver
    drawing-workspace --> design-tools
    cadara --> workspace-kit
    cadara --> modeling-workspace
    cadara --> workspace
    cadara --> merge-review
    cadara --> model-cache
    cadara --> model-io
    cadara --> model-mesh
    cadara --> storage
    cadara --> session
    cadara --> sync
    cadara --> scene
    cadara --> modules
    cadara --> annotations
    cadara --> assembly-module
    cadara --> modeling-module
    cadara --> materials
    cadara --> icara
    cadara --> viewport
    cadara --> computegraph
    cadara --> project
    cadara --> project-info
    cadara --> module
    cadara --> occara
    cadara -. wasm only .-> wasm-libc
    cadara -. native only .-> shots
    cadara -. native only .-> drawing-module
    cadara -. native only .-> render-setup
    cadara -. native only .-> sketch-solver
    icara --> sketch-text
    part-workspace --> workspace-kit
    part-workspace --> modeling-workspace
    part-workspace --> workspace
    part-workspace --> model-cache
    part-workspace --> model-io
    part-workspace --> render-setup
    part-workspace --> assembly-module
    part-workspace --> modeling-module
    part-workspace --> annotations
    part-workspace --> materials
    part-workspace --> icara
    part-workspace --> viewport
    part-workspace --> project
    part-workspace --> storage
    part-workspace --> module
    part-workspace --> occara
    part-workspace --> sketch-solver
    assembly-workspace --> workspace-kit
    assembly-workspace --> modeling-workspace
    assembly-workspace --> workspace
    assembly-workspace --> model-cache
    assembly-workspace --> model-mesh
    assembly-workspace --> render-setup
    assembly-workspace --> assembly-module
    assembly-workspace --> modeling-module
    assembly-workspace --> annotations
    assembly-workspace --> materials
    assembly-workspace --> icara
    assembly-workspace --> viewport
    assembly-workspace --> project
    assembly-workspace --> storage
    assembly-workspace --> module
    assembly-workspace --> occara
    drawing-workspace --> workspace-kit
    drawing-workspace --> workspace
    drawing-workspace --> model-cache
    drawing-workspace --> drawing-module
    drawing-workspace --> modeling-module
    drawing-workspace --> assembly-module
    drawing-workspace --> view-lines
    drawing-workspace --> model-io
    drawing-workspace --> icara
    drawing-workspace --> viewport
    drawing-workspace --> computegraph
    drawing-workspace --> project
    drawing-workspace --> module
    workspace-kit --> modeling-workspace
    workspace-kit --> workspace
    workspace-kit --> model-cache
    workspace-kit --> model-io
    workspace-kit --> model-mesh
    workspace-kit --> scene
    workspace-kit --> render-setup
    workspace-kit --> assembly-module
    workspace-kit --> modeling-module
    workspace-kit --> annotations
    workspace-kit --> materials
    workspace-kit --> icara
    workspace-kit --> viewport
    workspace-kit --> computegraph
    workspace-kit --> project
    workspace-kit --> project-info
    workspace-kit --> storage
    workspace-kit --> joining
    workspace-kit --> module
    workspace-kit --> occara
    workspace-kit --> view-lines
    modeling-workspace --> workspace
    modeling-workspace --> model-cache
    modeling-workspace --> model-mesh
    modeling-workspace --> scene
    modeling-workspace --> assembly-module
    modeling-workspace --> modeling-module
    modeling-workspace --> materials
    modeling-workspace --> viewport
    modeling-workspace --> computegraph
    modeling-workspace --> occara
    modeling-workspace --> project
    workspace --> viewport
    workspace --> icara
    workspace --> project
    modules --> model-cache
    modules --> assembly-module
    modules --> modeling-module
    modules --> drawing-module
    modules --> materials
    modules --> render-setup
    modules --> annotations
    modules --> project
    modules --> project-info
    merge-review --> assembly-module
    merge-review --> drawing-module
    merge-review --> materials
    merge-review --> model-cache
    merge-review --> modeling-module
    merge-review --> project
    model-cache --> assembly-module
    model-cache --> modeling-module
    model-cache --> drawing-module
    model-cache --> materials
    model-cache --> project
    model-cache --> occara
    model-cache --> model-mesh
    model-cache --> view-lines
    storage --> project
    sync --> project
    joining --> signaling
    connection --> joining
    connection --> signaling
    connection --> sync
    session --> connection
    session --> joining
    session --> project
    session --> storage
    session --> sync
    model-io --> assembly-module
    model-io --> modeling-module
    model-io --> occara
    model-io --> project
    model-io --> view-lines
    model-io --> drawing-module
    scene --> model-mesh
    scene --> modeling-module
    model-mesh --> modeling-module
    model-mesh --> occara
    view-lines --> occara
    assembly-module --> modeling-module
    assembly-module --> render-setup
    assembly-module --> project
    assembly-module --> module
    assembly-module --> occara
    materials --> project
    materials --> module
    materials --> modeling-module
    assembly-module --> sketch-solver
    drawing-module --> modeling-module
    drawing-module --> project
    drawing-module --> module
    modeling-module --> project
    modeling-module --> render-setup
    modeling-module --> module
    modeling-module --> occara
    modeling-module --> sketch-solver
    modeling-module --> sketch-text
    viewport --> computegraph
    viewport --> project
    computegraph --> computegraph_macros
    annotations --> assembly-module
    annotations --> modeling-module
    annotations --> project
    annotations --> module
    annotations --> occara
    render-setup --> project
    render-setup --> module
    project --> module
    project-info --> project
    project-info --> module
    texts --> texts_macros
    texts_macros --> text-catalog
    occara -. build .-> opencascade-sys
```

The graph has no cycles and nothing depends on the app. Four things in it
are worth knowing before reading on:

- `modeling-module` depends on `project` only thinly: `Attachment`,
  `AttachmentId` and one `impl ProjectInputs for ProjectView`
  (`crates/modeling-module/src/inputs.rs`, `walk/cache.rs`,
  `operation/reference_image.rs`, `operation/import.rs`,
  `built_model.rs`). Moving the attachment types would cut it.
- `modeling-workspace` depends on `assembly-module`: one view type serves
  both Part and Assembly tabs (`crates/modeling-workspace/src/viewport/state.rs`,
  `ModelingViewportState`).
- The workspaces reach past the view into `sketch-solver` (only
  `part-workspace`) and `occara` (export, Measure and some Part and
  Assembly files), and so does the shell for thumbnails, so rules about
  solving and kernel queries live in the UI crates too.
- `part-workspace`, `assembly-workspace` and `drawing-workspace` do not name
  each other. What they share, and what the shell lends them, is in
  `workspace-kit`, and only `cadara` names them all
  (`crates/cadara/src/workspaces.rs`).

### Glossary

- **Data, document.** A data is one module instance (a part, an assembly).
  A document is a named entry of the project holding a primary data, whose
  module sets its kind (`docs/specs/document-kinds.md`).
- **Step.** One feature of a part (a sketch, an extrude), stored in order
  in the part's `PersistentData`.
- **The walk.** Replaying a part's steps through the kernel into a built
  model (`crates/modeling-module/src/walk.rs`).
- **Draft.** A step open in its dialog, held in session data with its own
  undo history, previewed by the walk and written to the log only on
  Accept (`crates/modeling-module/src/session_data.rs`, `Draft`).
- **Rollback bar.** The marker in the Design tree after which the walk
  stops (`Rollback`).
- **Topological name.** How a pick of a face, edge or vertex is stored so
  it finds the same subshape after a rebuild (`TopoName`, `TopoRef`).
- **Lamport key.** The `(lamport, session)` pair every log entry carries,
  which orders entries the same on every replica.
- **Validator.** A `CacheValidator` (`crates/project/src/tracked.rs`): the
  record of what a computation read from a view, used to tell whether its
  result still holds on a newer view.
- **Stand-in, settled.** While a build runs away from the asking thread,
  the model built last stands in for it. A view showing a stand-in is not
  settled.
- **Background output.** A compute graph node returning `Background<T>`,
  whose work runs on another thread while its last output stands in
  (`crates/computegraph/src/background.rs`).
- **Scene graph.** The compute graph a viewport plugin builds, whose nodes
  turn the project into a model, a mesh and a frame.
- **Scene, overlays.** The scene (`scene::Scene`, `crates/scene`) is the
  surface a renderer draws: source meshes, occurrences, a material slot per
  body, clip planes and the view. Overlays are everything that draws over
  it (the list is in `crates/scene/src/lib.rs`), against the depth of the
  visible surface, seen through the scene's view and cut by its clip
  planes.
- **Erased primitive.** `ErasedPrimitive` (`crates/viewport/src/lib.rs`),
  the object safe wrapper the scene graph hands to iced's shader widget.

## 2. The life of an edit

The example: a click with the Line tool in an open sketch, then Finish.

```mermaid
sequenceDiagram
    participant I as iced
    participant VP as viewport::ViewportProgram
    participant U as UpdateStateNode
    participant App as App (shell)
    participant PW as PartWorkspace
    participant P as Project
    participant MC as ModelCache
    participant W as build thread or Web Worker
    participant G as scene graph nodes
    I->>VP: mouse event
    VP->>G: compute_scene (ModelNode, sketch overlay)
    VP->>U: ViewportEvent
    U->>U: Recognizer turns input into a gesture
    U->>U: tool pushes SketchChange requests into the outbox
    VP-->>App: Message::ViewportChanged
    App->>App: handle() then refresh()
    App->>PW: Workspace::refresh
    PW->>PW: catch_up takes the SketchChange requests, solves the sketch
    PW->>P: commit: draft edit as session change
    Note over PW,P: Finish
    PW->>P: StepDraft::accept gives ModelingTransactions, one ChangeBuilder
    P->>P: apply_changes_in appends one LogEntry, create_view replays
    App->>App: Autosave::poll writes project.log after 250 ms quiet
    I->>G: frame: compute_scene in prepare
    G->>MC: ModelNode: shown_tracked
    MC->>W: build away (native thread, or ViewChanges to the worker)
    MC-->>G: last model stands in
    W-->>MC: BuiltModel lands (on the web as bytes, only what the page lacks)
    MC-->>App: wake, Message::ModelLanded
    G->>G: MeshingNode (native: background thread, web: decode a part, place an assembly) then RenderNode
    G-->>I: ErasedPrimitive prepared and drawn with wgpu
```

Step by step, with the code that does it:

1. **Event to view state.** iced hands the event to the shader program
   `viewport::ViewportProgram::update` (`crates/viewport/src/lib.rs`).
   `ViewportPipeline::update` (`crates/viewport/src/pipeline.rs`) first runs
   `compute_scene`, so `ModelNode` and the sketch overlay nodes run on input
   events too, then the update node, and the program publishes the
   message the app gave it (`Message::ViewportChanged`,
   `crates/cadara/src/lib.rs`) only when the plugin state changed. The
   update node is `UpdateStateNode::run`
   (`crates/modeling-workspace/src/viewport/scene_nodes.rs`). It copies
   the `ModelingViewportState`, which shares its parts with the old one
   until it writes them (section 3.7), feeds the raw input to the gesture
   recognizer (`crates/viewport/src/gesture.rs`, `Recognizer`, which
   decides click versus drag by travel), and dispatches the gesture. For a sketch tool,
   `viewport/sketch_input.rs` and `viewport/sketch_mode.rs` compute the
   shape, `viewport/inference.rs` adds the inferred constraints, and the
   result goes into the view state's outbox as `ViewRequest::SketchChange`s.
2. **Shell to workspace.** `App::update` (`crates/cadara/src/lib.rs`) runs
   `handle`, which does nothing for `ViewportChanged`, then always
   `App::refresh` (`crates/cadara/src/refresh.rs`). That polls autosave and
   thumbnails, syncs settings into the view state, and calls the shown
   workspace's `refresh`. For a part this is `PartWorkspace::catch_up`
   (`crates/part-workspace/src/refresh.rs`), which takes those requests out
   of the view state with `Outbox::take`.
3. **Solve and commit to the draft.** `PartWorkspace::solve_edit`
   (`crates/part-workspace/src/sketch.rs`) asks `sketch_commit::solve_edit`
   (`crates/modeling-module/src/operation/sketch_commit.rs`) for the changes
   with the solved moves and commits them. Only the
   `edit_sketch_keeping_shape` entry point refuses a change that collapses a
   curve, the plain `edit_sketch` that drawing clicks use does not check.
   Both refuse a curve drawn on a point the sketch does not hold and delete
   such curves an older log stored, which `Sketch::apply_change` still takes
   so a saved log replays as it did.
   An open sketch is a draft, so the edit is a
   `SessionChange::CheckpointDraft` plus `EditDraft`
   (`crates/modeling-module/src/session_data.rs`) through
   `workspace::Context::commit` (`crates/workspace/src/context.rs`).
   Session transactions never enter the log
   (`PendingChange::SessionTransaction`, `crates/project/src/oplog.rs`),
   but the first change of a session, also a session only one, appends a
   `NewSession` entry (`Project::ensure_session`,
   `crates/project/src/lib.rs`). The draft keeps its own undo history
   (`Draft::history`, `Draft::redo`).
4. **Accept into the log.** Finish calls `PartWorkspace::accept_draft`
   (`crates/part-workspace/src/draft.rs`), which asks `StepTool::accept`
   (`crates/modeling-module/src/tool.rs`, over `StepDraft::accept`) for the
   persistent `ModelingTransaction`s and session changes, records them on
   one `ChangeBuilder` and applies it with `Project::apply_changes_in`
   (`crates/project/src/lib.rs`). That appends one `LogEntry` holding
   `LogPayload::Changes`, scoped to the data so it is one undo step of that
   data. `Context::commit` then calls `Project::create_view`, which extends
   the cached `Replay` with the new entries (`crates/project/src/replay.rs`)
   and applies session and shared data on top.
5. **Autosave.** `storage::files::Autosave::poll`
   (`crates/storage/src/files.rs`) wakes when the log grew or a new view
   appeared (`view_changed`, which is how draft edits reach the recovery
   file without a log entry). After 250 ms without change (at most 1 s,
   `Autosave::QUIET`, `MAX_DELAY`) it puts together a `Save`
   (`crates/storage/src/save.rs`): the log when it grew, and the view when
   the recovery file may not hold its open drafts. Of the log only the
   entries gained since the last save are serialized (`GrowingLog::take`,
   `crates/project/src/growing.rs`). `Save::run` compresses them behind the
   compressed entries before them, serializes the drafts of the view
   (`crates/storage/src/sorted_json.rs`) and writes the files that changed,
   natively on a thread of its own, one per project at a time
   (`Autosave::on_threads`), which a later `poll` lands. `Autosave::flush` (closing, moving and
   exporting) waits for that thread and writes the rest itself. The order
   of the files is in section 3.9. The log write is guarded
   (`write_guarded`): it replaces
   only the log this autosave read or wrote (a BLAKE3 `Revision`) and first
   keeps the stored log under `backups/` when loading upgraded it. While
   that copy is due, a log that only grew by user state is not written
   (`Autosave::log_due`). Natively the write is atomic and holds a lock on
   `project.lock` from the read to the rename, waiting at most 200 ms
   (`DiskStore`, `crates/storage/src/fs/disk.rs`), in the browser it
   goes to IndexedDB (`BrowserStore`, `crates/storage/src/fs/browser.rs`),
   both behind the installed `Store` (section 3.9). A log another
   window stored in between is left and reported by `take_changed`, from a
   save on a thread by `Autosave::take_replaced`, and
   `project_io.rs` joins it with `merge_remote` or keeps its own version as a
   copy project (`docs/specs/saved-format.md` section 12).
6. **Rebuild.** The frame runs the scene graph again
   (`ShaderPrimitive::primitive`, `crates/viewport/src/lib.rs`, called from
   `prepare`). `ModelNode` (`scene_nodes.rs`) asks
   `ModelCache::shown_tracked` (`crates/model-cache/src/lib.rs`). The cache
   keys entries by data and build kind and checks each against the new view
   with the validator its build recorded. On a miss it starts a build away
   from the asking thread: natively on a new thread
   (`crates/cadara/src/builds.rs`, `native::Threads` of
   `crates/workspace-kit/src/background.rs`), on the web in a Web
   Worker that holds a replica of the project and gets the view changes
   since the last request (`crates/cadara/src/worker.rs`,
   `model_cache::Remote`, `crates/model-cache/src/remote.rs`). Until it
   lands, the model built last stands in and the view is not settled. With
   no model yet, natively the build still runs on a thread and the asking
   thread waits for it up to 100 ms (`first_away`, `FIRST_WAIT`,
   `crates/model-cache/src/background.rs`) before an empty model stands in.
   The build itself is `PersistentData::build_shown_cached`
   (`crates/modeling-module/src/walk.rs`), which resumes from the walk cache
   (section 3.3).
7. **Landing, mesh, frame.** A landed build wakes the app
   (`background::wake`, `Message::ModelLanded`). `ModelNode` now returns the new
   model, `MeshingNode` returns a `computegraph::Background` that meshes it
   through `MeshCache::mesh` (`crates/model-mesh/src/mesh_cache.rs`). Natively that work
   runs on a thread (`background::spawner`, set in `tabs.rs`) on a shape the
   model cache already triangulated on the build thread before publishing it
   (`ModelCache::build_data`, `rich_mesh::triangulate`), with a bound on the
   triangles of very large round shapes (`Shape::triangulate_bounded`,
   `docs/specs/background-rebuild.md`). On the web there is no spawner: the worker's
   cache triangulates a part the same way. A part asked for itself comes with its mesh as bytes
   (`Derived`, `rich_mesh::mesh_with`), which the page only decodes (`rich_mesh::mesh_of`).
   Of a part an assembly shows the page reads the mesh off its shape as its message lands
   (`MeshCache::source`), and moves those meshes into place in the frame, copying the ones that
   did not move, as the native thread does. A model also keeps
   the tables picks look its faces and edges up in (`Lookups` in
   `modeling-module`), made on first use. `RenderNode` wraps
   state and mesh into an erased primitive, which `viewport/rendering.rs`
   prepares and draws with wgpu.

### What runs on the UI thread

The complete list found, since it is the part most likely to matter:

- The scene graph on every input event and every frame, including
  `ModelNode`'s cache lookup and the sketch nodes below
  (`ViewportPipeline::update`, `ShaderPrimitive::primitive`).
- The regions of a shown sketch in two cases only: on the web, which has
  no spawner, and for a press or lift that comes before they are found
  (`sketch_picks::visible_sketches`), which finds their outlines but no
  kernel faces. Otherwise `SketchRegionsNode`
  (`crates/modeling-workspace/src/viewport/sketch_regions.rs`) finds and
  meshes them on a background thread (section 3.7).
- The conflict search of the active sketch (`SketchDefinitionNode`, bounded
  by `WORK_BUDGET` in `crates/sketch-solver/src/conflicts.rs`).
- A drag solve on every pointer move of a point or curve drag
  (`DragSolver` from `viewport/point_drag.rs` and `curve_drag.rs`, inside
  `UpdateStateNode`). Where the constraints keep the point from the cursor,
  the solve may take all 200 of its steps.
  For each spline points are held on, the system remembers its last two
  placements and where on it each point was found, which saves time and
  changes no result (`crates/sketch-solver/src/placements.rs`).
- The sketch solve of every committed edit (`sketch_commit::solve_edit`).
- The hover pick of a frame, a click's pick and the pick a zoom starts
  from, through the mesh's index of boxes (`picking.rs`, section 3.7).
- View creation on every commit. A view shares each data with the kept replay
  behind an `Arc` and copies only the data the change writes. An
  ordinary edit replays only the entries it appended, on top of the kept
  replay of the branch (`Replay::extend`). The forks an assistant's command
  is planned and checked in go on from copies of it
  (`Project::fork_going_on`).
- An Undo or Redo outside a draft applies the changes after the newest
  replay snapshot below the entry it reaches again (section 3.13), sketch
  solves inside `apply` included. `Replay::follow`
  (`crates/project/src/replay.rs`) finds the entry in the kept walk of its
  session and changes its mark alone, which holds while the session is on
  the shown branch and the entry is a change. By the rules of version 2 the
  changes applied after that entry were written apart from what the branch
  shows now, so replaying them makes the rules (`LateRules`), a walk over
  the whole log. A change undone itself needs none once a Redo brings it
  back over the entries its writer had (`Turns::settled`), so a run of
  Undos and Redos makes none. An Undo in another branch's session changes
  nothing here (`Replay::turn_elsewhere`), unless it reaches project wide
  data or the log holds an import of format version 1, which names nothing
  it took and so follows what the source undoes later. Those, an import
  into the branch, an Undo of one and an entry that sorts before the last
  make `create_view_at` fall back to `Replay::full`, which sorts the whole log and works out what every entry means, as opening
  a project does. So does the first view of another branch, while switching
  back to one of the last four goes on from its kept replay (section 3.13).
  The cost of an Undo grows with how far below the tip the undone entry
  lies.
- Taking in what others wrote once a thread replayed it
  (`Project::take_caught_up`): the entries move into the log and the view
  is swapped. The first arrival also copies the project (`Follower::new`).
  The replay itself runs here too on the web, which has no threads, and
  natively once the user's edits threw every replay away for a second
  (`PATIENCE`) and the last one took under a second (`SHORT`), where none can
  come in between. Then it rests for nine times
  its length (`REST`, `crates/cadara/src/arrivals.rs`).
- Autosave serializing the entries the log gained, at the first save of an
  open project all of them (`GrowingLog::take`), and the files
  beside the log when they changed. In the browser also compressing the
  entries and serializing the open drafts with every undo step they keep,
  which natively is on the thread of the save like every write.
- Keeping the card of the project a save wrote (`keep_cards`).
- The Projects page listing, which reads and hashes every log whose card
  changed since the last listing and, but for the first one, replays those
  without a current `card.cache` (`scan`, section 3.9).
- Opening History copies the project to its present and draws it. What the
  timeline lists is read away from it (`history_mode/reading.rs`), for which
  opening waits up to 100 ms and a frame after a change to the log up to
  16 ms (`Manner`), and in the browser each frame reads for 12 ms (`SLICE`),
  however many messages come before it (`FRAME`).
  Making the marks of what was read runs here.
- Natively, waiting for a build just started before the model built last
  stands in: up to 16 ms (`WAIT`), or up to 100 ms for the first build of a
  data (`FIRST_WAIT`, both in `crates/model-cache/src/background.rs`).
- Natively, waiting up to 16 ms for the answer to a question of Measure
  (`WAIT` in `crates/workspace-kit/src/analysis/measure/job.rs`), and on the
  web the questions `Question::large` of `crates/model-io/src/measure.rs`
  finds small.
- Interference's broad phase (a box per source, read from its
  triangulation, then a sweep over the placed boxes) and the meshing of
  the overlaps found into the red ghost, again each time a pair lands
  (`crates/workspace-kit/src/analysis/interference.rs`). On the web also
  writing the shapes to compare for the worker, and the comparisons
  themselves, one pair between two frames, when no worker starts.
- Export's wait for the model (`ModelCache::built_soon`, `SOON_WAIT`).
  The files are made elsewhere, see "Where background work may run" in
  section 4. With DXF chosen the dialog
  also reads the outline of the picked face (`Flat::of_face`), once per model,
  while it is drawn (`OutlineCache`), but never waits there for the model
  (`ModelCache::built_now`, `ModelCache::shown_now`).
- The picture of the 3D print dialog, drawn again when it is turned, zoomed or
  changed, and the turning of one body when a face is put down. On the web
  also reading the bodies once per change of the model, in slices of about
  12 ms between which the page draws (`background::Slices`). Reading the
  triangles of one body is one slice, however long it takes.
- On the web: writing the solids of an export into the request of its worker
  (`crates/workspace-kit/src/export/remote.rs`), without their triangles, and
  the text of a DXF file, whose curves the dialog already read.
- On the web: for each build request, `ProjectView::changes_since` compares
  every data and serializes every changed one whole as JSON
  (`crates/model-cache/src/remote.rs`, `crates/project/src/replica.rs`),
  about 1 ms with a sketch of 500 curves, landing the reply
  (`ModelCache::land`), about 60 ms for a plate of 1,000 faces, mostly
  reading its shapes, and moving the meshes of an assembly's parts into place.

What does not run there: walks (natively on build threads, on the web in
the worker), reading a picked STEP file and comparing it with the imports it
replaces (the same, `crates/workspace-kit/src/step_file.rs`, `Replica::read`,
`Replica::compare`) and, natively, reading, hashing and compressing the file of
a reference image or a `.hinagata` archive (`crates/workspace-kit/src/picked_file.rs`,
which any file the user picks can go through), meshing of built models and
replaying what others wrote.

## 3. The areas

### 3.1 Project and saved format (`crates/project`)

Owns the project as a log of changes, views made by replaying it, undo and
the file format.

- `Project` (`crates/project/src/lib.rs`) holds `log: Vec<LogEntry>`, the
  session and shared data of open data in memory, attachments, a kept
  `Replay` of the whole log per branch viewed last, replay snapshots, and
  the undo state of the current session.
- `LogEntry` (`oplog.rs`) carries a Lamport key, a wall clock for display
  only, an optional `scope` (the data whose undo history holds it), from
  format version 2 the keys its writer had seen (`seen`), and a
  `LogPayload`: `Changes`, `UserState`, `Undo`, `Redo`, `NewSession`,
  `Checkpoint`, `MergeBranch`. A `Change` creates, moves or deletes
  documents, folders and data, or carries a module `Transaction` or
  `UserTransaction` as type erased args, creates data at a fixed id on
  first use (`EnsureData`, ids from `fixed.rs`), settles a review item
  (`Resolve`) or copies a document (`DuplicateDocument`).
- `ProjectView` is the replayed state. `Replay::full` sorts the log by key,
  resolves which entries undo and redo cancel per session (`resolve.rs`,
  `compute_active_keys` in `replay.rs`), filters by branch, and applies
  changes through each module's `DataSection::apply`, starting from the
  newest replay snapshot (`snapshots.rs`) whose entries it applies alike.
  `Replay::extend` replays only the entries `Replay::follow` went over,
  among them an Undo or a Redo that reaches an edit of its own session,
  for which it goes on from the newest snapshot below that edit
  (section 2). A log with any entry carrying `seen` replays by the rules
  of `docs/specs/history-semantics.md` instead (`Replay::full_by_rules`).
  There `Replay::follow` also goes past changes, user state and merges of
  other branches, of which only changes to project wide data apply, and
  refuses their Undo and Redo. In that replay `rules.rs` reads each branch's
  history from what the entries name, the imports it routes and the entries
  in effect, and `review.rs` lists the writes that compete
  (`Project::review_items`, `choose`).
  The source of a copied document is the state its branch showed just
  before the copy. The replay keeps that state until it ends, so it
  replays no edit again for a copy (`Apply::sources` in `replay.rs`).
  It still works out which entries count there, so opening costs the
  number of copies times the length of the log.
  The repairs of its section 16 run in the replay
  for entries with `seen`. `places.rs` puts down documents and folders: one
  that would share a path is numbered, one in a deleted folder moves to its
  parent, with a `ViewReport`, and paths follow folders moved apart.
  `repairs.rs` gives the transaction to apply instead of one that names
  something removed, moved or renamed apart, and lists the edits without
  effect (`Project::lost_edits`) by watching the replay (`replay::observe`).
  `names.rs` tells which parameter each writer meant by a name from the
  entries they had, and which free name a new one gets whose name is taken.
  The rest it reads from what the replay notes in its `State` (`Taken`), which
  must follow from the entries applied alone, since snapshots keep it.
  `reach.rs` answers what a writer had from one count per session. An entry
  whose writer had everything the replay read runs without the repairs, and
  only such an entry extends the last view (`continues`). The
  `history_hooks.rs` of the modeling and the assembly module say what each
  transaction edits, adds and removes (`EditsObjects`), the modeling module's
  also what it sets, releases and follows and which sketches an entry changes
  (`SolvesParts`). Replay marks a sketch edited apart
  (`Step::merged`), and the walk solves it.
- `graph.rs` reads what the entries name: the heads of a log, what a list
  of keys reaches and the root it records.
- `receive.rs` takes entries of another peer (`Project::receive`): it
  refuses what the stored form makes invalid and other content at a held
  key, holds an entry aside until the entries it names are in the log, and
  reports what a loaded file breaks (`load_reports`). A file with an entry
  naming a later one does not load (`FromBytesError::NamesAhead`), so
  following names always ends. An entry's clock has to be one above what it
  names, so none can use up the clocks.
  `bounds.rs` refuses an entry of another peer for a text or number no app
  writes: it walks the entry as it serializes, so a new field is looked at
  too, and asks `DataSection::check` of its module for the rest
  (`docs/specs/sync.md` section 7).
- `deep.rs` reads and writes names that nest hundreds of levels without
  recursing into them (`docs/specs/saved-format.md` section 4). Reading folds
  a deep `parents` to a text (`fold`), writing puts it back (`unfold`), and
  whoever reads or writes a saved file goes through one of them. The names
  themselves read and write that text in `topo/deep_names.rs` of the modeling
  module. `apply_changes` refuses names past the limit.
- `follower.rs` replays what arrived away from the project the user works
  in. A project that defers its arrivals (`Project::defer_arrivals`, off by
  default) leaves them all aside, except those a log it joins holds
  (`merge_remote`). A `Follower` is a copy of the project that
  another thread may hold: `news` hands it what the project has and it lacks,
  `catch_up` replays that, and `Project::take_caught_up` moves the entries
  into the log together with the replay, the snapshots and the parts of the
  view made there. It takes nothing (`NotCaughtUp::Changed`) when the log,
  the branch or the user changed meanwhile, and the next `catch_up` holds
  both. An entry is in the log and in the view or in neither, so what the
  user writes names only what they saw. Losing a follower loses nothing,
  since the entries still wait aside, where they are also saved. A replay
  that panics is taken back, the entry it panicked on is found by halving
  and the rest is replayed without it. The project then keeps that entry
  aside as `unreadable` and tries it again only once it opens anew.
- `private.rs` says what a project may write now (`Access`,
  `write_refusal`) and keeps the user state of a viewer beside the log,
  applied to the latest view and written as one entry once the
  viewer may write. A guest's project also keeps the key its host gave it,
  which `ensure_session` makes session ids from. The working copy of an
  assistant has `Access::OwnBranch` and, beside it, may write the material
  library of that branch (`allow_material_library`) if its grant may write
  and the person has `Access::Edit`. No other data all branches share goes
  with it, and no fork, file or guest has it. `renumber.rs` makes the copy of `Save a copy`, with
  the clocks numbered anew where the log has no next one. The shell shows
  a refusal in the file banner (`edit_project`, `Context::commit`).
- `admission.rs` is the host's side of a live session: `Admission` holds whom
  the host admitted, their `Access` and session key, and judges each entry of a
  guest (`Admission::judge`) without changing the project. What it refused it
  notes in the caller's `Judged`, one per connection. `lookup.rs` is what it
  looks up of the log and the entries aside: session starts, branches and the ids
  of data, kept by `index_log`, so no entry costs a walk over the log. An `Admission` is no
  part of a `Project` and the log says nothing of it. `refused.rs` is the guest's
  side: the copy that keeps refused work (`Project::refused_work`) and the one place
  where a log gets shorter (`Project::drop_refused`, called by `Peer::let_go` of
  `sync` alone, which knows what the host says by then). Whatever remembers
  positions in a log compares `Project::times_dropped` (`Follower`, `Peer`,
  `GrowingLog`, `Autosave`, and in the shell `App::log_mark` and `thumbnails.rs`).
- `beside.rs` writes and reads what a project keeps beside its log over a
  restart: the entries waiting aside with the refused keys, and a guest's
  access, session key and user state (`waiting_to_bytes`, `viewer_to_bytes`).
  `beside_mark` says when either changed. `receive.rs` bounds what waits
  and what was refused.
- `switch_branch` parks the session and the session data of the branch it
  leaves (`Project::parked`, `parked_data`) and resumes those of the
  branch it opens, so each branch keeps its Undo and open drafts.
  `create_branch_at` and `merge_branch_at` check the history they take
  (`check_taken`) before writing. The shell calls them from
  `crates/cadara/src/branch_switch.rs`, a merge without its review only for
  the debug driver.
- `branches.rs` is the module of the project wide branch list, writes
  forks (`create_branch_at`) and lists the branches with their authors
  (`branches`), `duplicate.rs` writes the copy of a document, and
  `hooks.rs` holds the optional module hooks a review and a copy use.
  Assembly registers the remap of a copy (`RemapReferences` in
  `crates/assembly-module/src/references.rs`), which points a copy's
  placements and inline part list at its own inline parts, Drawing does so
  for its views, and Part, Assembly, Drawing and the render setup register
  the transactions that write a state from nothing (`WritesState`).
- `copying.rs` gives what a copy holds its new ids, for `duplicate.rs` and
  for a copy into another project. That one goes `ProjectView::take_documents`,
  which takes a document with everything it reads,
  `materials::plan_copied`, which finds or adds the materials and keeps those
  only a merge brought, and `Project::plan_documents`, which writes the changes and proves on empty
  data that they give what was taken and name no document or data of either
  project. `modules::copy_document` runs the three
  and applies them only when all succeed.
- `Project::load` (`saved.rs`) keeps the last entry of a key a damaged file
  holds twice, so a replay can tell entries apart by their keys.
- `review.rs` derives the open items of a branch, the fields with competing
  writes, and writes choices. `proposal.rs` works a merge out on read only
  copies (`Project::propose_merge`): the open branch before it, the source
  as taken and the result, on which the choices of the review apply at once.
  Only `MergeProposal::accept` writes to the project, the merge as one entry
  and one entry per choice, copied from the result, so nothing replays again.
  `branches_behind` finds the branch each competing change of an item came
  from.
- The crate `merge-review` words these items, the lost edits and the view
  reports. `Session` is an open review: the proposal, a view of each of its
  three states and the list. Opening it, a choice and `refresh` (the open
  branch changed) replay the project and belong off the drawing thread.
  `Session::check` stays on it: it asks the project's own `ModelCache` for one
  model after the other (`built_now`, `shown_now`), without waiting
  where the cache builds in the background, the result first and the two
  branches only where the result shows a problem, and lists what fails or was
  repaired in the result alone once the last one is checked. The models stay
  in the cache until `release_copies`, also when the session is dropped. The
  shell shows it in History (section 3.9, `history_mode/review.rs`).
- `Project::history` (`history.rs`) describes every entry in log order:
  key, its own wall clock, user, branch, undo scope, kind, a label from the
  module's `undo_history_name` or the structural change, the data and
  documents it touched, whether it is undone and which entry an Undo or a
  Redo reached (`resolve::per_session_reached`). An entry is described on
  the branch of its session. `position_at` maps a time to the longest run
  of entries made no later, whose last entry's key names the history row.
  `History::marks_on` (`history/marks.rs`) lists the entries the history
  of one data shows on a branch, once each: direct when they changed the
  data, component when they changed data it read right before or after
  them through `DataReferences` on the branch of the entry, and other for
  a merge that brought neither. Edits of other branches show through the
  merge that brought them (`History::brought`, by the rules the replay
  follows), and their Undos and Redos while the branch shows them.
  `history/shapes.rs` replays the log for it in one pass, applying only
  changes of documents and data and the transactions of modules with
  references. It replays each entry only on the branches the entry
  changes, so the cost follows the entries and not the entries times the
  branches. A branch goes on from the replay of the one it starts from at
  the point it took. The branch is replayed again at a later merge into it
  and at an Undo or Redo of a merge, of a document or data change or of
  any transaction of a module with references (every Assembly edit), from
  the newest snapshot of a line of its own. A log with a merge of format
  version 1 replays each entry on every branch. The lines are never shared
  with views, since the light registry keeps the module ids a snapshot's
  fingerprint checks. The history is built whole and not cached. The
  History timeline of the shell reads it when History opens and again
  when the log grew, away from the UI thread (section 3.9).
  `Project::history_in_parts` and `Project::review_items_in_parts` await a
  pause between two entries, merges or fields, so the page can do it in
  slices, and dropping either stops it. `parts::whole` runs them through.
- `Project::read_only_at` (`read_only.rs`) copies the project right after
  one entry, a full `LogKey`: the entries up to it in key order, with
  `UserStateAt::Present` the per user state entries after it, and no
  session or shared data, so no open draft. The copy has a project id of
  its own, so nothing planned on one applies to the other. It also knows
  the project it was made of (`copy_of`), so a validator recorded on the
  project or one copy of it holds on another while what it read is alike
  (`CacheValidator::is_cache_valid`), and
  `carry_view_state` hands what one copy kept for the user to the next,
  without its session data, where a draft opened in History would live. It
  goes on from the replay of the point looked at last or a copy of the one
  of the whole log (`Replays::below`), so a step ahead replays the entries
  between two points alone, as `Project::view_right_after` does. A step
  back, or over what `Replay::follow` refuses, plans the log again and
  starts from a snapshot line kept for copies (`Snapshots::browsing`, by
  `Upto::Key` in `replay.rs`), and so does every step in a log that is not
  in key order. Neither drops the snapshots the project's own views start
  from.
  `ChangeBuilder::writes_log` tells changes that only touch session and
  shared data from those that write the log.
- `ChangeBuilder` records changes against a view and is applied with
  `apply_changes` (project scope), `apply_changes_in` (one data's undo
  history) or `apply_user_state` (no undo, `UserState` payload).
- `TrackedProjectView` (`tracked.rs`) records every read into an
  `AccessRecorder`, frozen into a validator. The model cache and the scene
  graph's `ProjectState` rely on it. A read can be narrower than the whole
  persistent data: `TrackedDataView::persistent_part` records one named
  part of it (`AccessEvent::AccessPersistentPart`), which holds while the
  module's `DataSection::part_eq` finds the part equal, and `reaches`
  records only the references of each data it visits
  (`AccessEvent::References`).
- Saved format: `format.rs` (`encode`, `decode`) writes `CADARA`, a `u16`
  `FORMAT_VERSION` and zlib deflated JSON. `saved.rs`
  (`Project::to_bytes`, `from_bytes`) puts the module versions of every
  module the log uses in the body, and `ModuleRegistry::check_versions`
  (`module_data.rs`) refuses a file using an unknown module or a newer
  format or module version. Spec: `docs/specs/saved-format.md`, section 11
  for what the compatibility promise covers.
- Boundary: modules reach the project only through `DataSection` and
  `Module` (`crates/module/src/lib.rs`). The registry deserializes erased
  args through a thread local raw pointer set by `saved::with_registry`
  (`MODULE_REGISTRY`, `module_data.rs`).
- Joining and copying logs: `merge.rs` (`merge_remote`, a set union of two
  logs by key through `receive`, no transport, called only to join a log
  another window saved, tried on a `fork_replica` first since `receive` may
  leave entries out) and `merge_branch`, the unchecked merge of format 1
  logs and tests. `fork_replica` is also reached through
  `Project::as_new_project`, which `crates/cadara/src/example.rs` calls for
  the example project. The format carries branches (`NewSession` holds a
  `BranchId`, `Replay` filters by branch).
  `resolve.rs` is real and runs on every replay and undo. `replica.rs` is
  real but is not the multi-user replica its name suggests: it serializes
  view deltas for the web worker (`ViewChanges`), sending every data some
  section of which changed, whole.
- Sync (`crates/sync`, spec `docs/specs/sync.md`): a `Peer` holds the state
  of every connection of one open project and has no clock, thread or
  network of its own. `Peer::pump` reads what a `Transport` brought, hands
  entries to `Project::receive` and sends what the other side lacks. The
  caller lends it the project, the count of entries stored on the device
  and its `Files` for each call, so the project stays the only owner of the
  log. The peer of a host holds the `Admission` and asks it about every entry
  of a guest before it hands it on, and a guest's gives its project what the
  host lets it write.
- Connections (`crates/connection`): `Hosting` and `Visiting` hold a `Host`
  or a `Guest` of `joining` and do the steps these return: talk to signaling
  services (`Socket`), make and answer connections (`Connection`) and call
  the caller's `Store`. The two sides prove the code over the socket.
  A `proof::Channel` from that exchange seals the request, the request
  code exchange and the decision. Only after `Store` succeeds and `Host`
  still has that caller does `Hosting` send approval. A returning guest
  proves its pass. `HostSession` checks the participant and user against
  the open project's current `Admission` before releasing approval.
  Only then does `Visiting` make a WebRTC offer. The host keeps the
  signaling link with the caller until it dispatches the answer, so a
  write cannot delay it past cancellation, expiry or revocation. The same channel seals both descriptions,
  including the certificate fingerprints. The guest confirms the direct
  connection before the host sends the pass and title there and reports
  the connection to the session. No guest gets a pass the host forgot.
  The write may succeed later
  (`Stored::Later`), as in a browser, whose storage writes in the
  background. Only who is thrown out hears so and is
  gone at once. The caller pumps them like a `Peer`
  and is woken when something arrived. Sockets and connections run on the
  one thread of a `Network` and reach the caller through bounded queues,
  and a side that doesn't read makes the other one wait. A pump that leaves
  messages behind wakes the caller again. A `Connection` is
  the `Transport` of a `Peer` and has a channel of its own for `joining`.
  What a guest sends for `sync` before it is let in ends its connection.
  The end of a connection is told after the messages that arrived before it
  were read. On the web (`src/web.rs`) the same types stand on the
  browser's own `WebSocket` and `WebRTC`, whose events fill the queues on
  the page's one thread. A page can't make the other side wait, so a
  connection with 64 MiB unread ends, with 1 MiB before a host let the
  guest in. It doesn't see the pings of a service
  either, so a `Socket` opens and closes a room of its own every 30 s and
  counts as lost after 75 s without an answer. The times and sizes both
  share are in `src/limits.rs`.
  On the local network (`nearby.rs`) the app of a host is a signaling
  service itself: `Nearby` runs a `Service` on a free port, where only this
  device opens rooms, and announces it with `mdns-sd`, one for all sessions
  of the device. Each `Hosting` listens there like at any other service, but
  a guest that comes back has another room there, made from its secret and
  the announced name, so nobody nearby learns the one of the service on the
  internet. A guest's `Visiting` calls that service and the hosts its
  `Search` finds, a few at a time, stays with the first that proves it knows
  the code, and offers a code to at most five (`joining::MOST_HOSTS`), one of
  them kept for the service on the internet.
- Sessions (`crates/session`): a `HostSession` and a `GuestSession` each hold
  the `Peer` of one project and what connects it, and are pumped with the
  project lent as a `Local`. They end no exchange over a change of the
  network: a guest keeps its `Peer` through every reconnect and comes back
  with its pass. A guest goes on in a copy it has only with the host the copy
  came from (`GuestSession::has_copy_in`, `joining::HostKey`). What must
  outlive the app lies in `host.state` and `join.state` in the project folder
  (`docs/specs/saved-format.md` section 14.16). Which files of this device may
  leave it belongs to the project, not to a session: `Project::is_given`
  (`crates/project/src/given.rs`) knows the files the user added, a peer sent or
  an archive held, `sync` and the export ask it, and the autosave joins the list
  into `given.state` before it writes the log. `storage::beside::read` adds what
  the list lacks as a project opens, and asks `storage::named` which files the
  other projects name. `Device` holds what all sessions
  share, the network thread, the settings and the search on the local network.
  In the browser the
  `storage/src/fs/browser/connection.rs` reads and cleans the connection
  file in one IndexedDB transaction before it enters the mirror. On Save
  the same transaction compares the file with the mirror before changing
  it. A record missing its bytes stays outside the mirror. The tab keeps
  a fingerprint of its metadata for this comparison. If the read transaction
  fails, there is no fingerprint and the tab must reload before saving.
  Only after the write commits does the shell apply the settings, including
  the password held in this tab alone. The settings file tells
  `HostSession::listen` and `GuestSession::pump` to wait for it
  (`docs/specs/joining.md` section 3).
  The app side is `crates/cadara/src/sessions.rs`. `App` pumps every session
  after each message and once a second, right after the autosave: `Local`
  says how much of the log is stored (`Autosave::stored`), and nothing is
  passed on before it is. What arrives waits aside in the project and joins
  the log through `arrivals.rs`, like what another window saved. A project
  stays open without a tab while its session runs or it is connected. The
  boxes over every page are in `session_boxes.rs`: a box that covers the page
  and keeps keys from it (`App::session_box_takes`), and the request of
  whoever waits to be let in, beside which the page goes on. The
  host's sessions go on when the app starts, a guest's when its project
  opens. Before a session ends or a guest is removed, `take_rest` reads,
  replays (`finish_arrivals`) and stores what they had already sent, so they
  hear that it is stored. End discards pending admissions and opens. Before
  sending final notices, `Kept::can_notify` checks the host revision on disk
  or its notice in the browser. A guest on a direct connection can otherwise
  hear End from a window that missed the takeover. Either way End drops all
  connections and its share of `Nearby` at once. Only local writes can
  keep an ended host in the app. A per-project value in `.library/hosting`
  changes on end so a stale `host.state` cannot restart that session.
  A guest's `Peer` tells what waits (`Peer::waited`) from what the host said
  to hold (`Told`), which `join.state` keeps over a restart.
  After an offline removal, `GuestSession` checks its own keys in batches
  over sealed signaling links. `HostSession` answers from the current log
  and entries waiting aside. This path carries neither grants nor entries
  and never creates a direct connection. Each reply updates only the
  entries it covers in `Told`. When the answers arrive or the room is
  gone, the guest uses the usual offline copy path.
  `sync_status.rs` turns that into the line on the card and in the title
  box after every pump, read anew when the log or the connection changed and
  else at most once a second. `offline_copy.rs` moves what a host refused, or
  what never arrived before a session ended, into a project of its own: it
  writes the copy first, and only once the store is not `busy` any more and
  `Store::read_stored` gives the copy back, the shared project lets go of the
  work. In the browser that is a later call. It never deletes a copy, since
  another window may have drawn in it: one that is outdated or gone is
  followed by a further one. It looks through the log again only after the log
  or what the host said changed (`Peer::said`).
  `others_drafts.rs` shows people in a session each other's open drafts. It
  asks the workspace of each open tab for its draft
  (`Workspace::shared_draft`), puts it into the peer's slot of that data at
  a pace that falls with its size, and hands what others show there to
  `Workspace::show_drafts` after the changes that arrived. What comes in is
  bounded before it is parsed, read once per state
  (`Workspace::read_draft`), and what doesn't read or fit shows nothing.
  One window hosts a project. It has the `Hold` of the project while the
  session runs, and writes `host.state` against the revision it last read
  or wrote, so it also notices another window where nothing locks.
  `Hosting` waits for a guarded write before each connection to a service,
  including retries, since a disconnected host can miss `Replaced`.
  It checks again for room opens after the greeting or a timeout, and for
  a guest coming back on an existing connection. A `Replaced` on any line
  discards the queued work of all lines before pending writes can release it.
  A browser tab can sleep between a successful write and the pump that
  takes its result. The guarded write leaves a notice in `localStorage`
  for that revision. Each exchange with existing guests checks it too,
  including the final drain before Remove or End. While a notice is missing,
  the tab pauses the exchange and tries a guarded write. If another tab
  has taken over, the old tab drops its connections without saying End.
  A successor, End or project deletion invalidates it inside the transaction
  that owns the file. An abort can force another guarded write.
  End during startup stops local work immediately. Only a successful first
  save gives a new session a generation to retire. In a browser the end
  marker and the host revision are checked in the same transaction before
  advancing the marker, also on recovery. Both `folders::end_host` and
  `folders::write_host` follow project moves in that IndexedDB transaction.
  A refusal leaves the project log alone. Only `remove_stored` retires a
  deleted host, while it has the file being removed. A stale folder name
  cannot establish deletion. Restoring edits from a tab's mirror leaves out
  the deleted host.
  A `HostSession` without the session `is_elsewhere`: it closed every
  connection, and the app refuses
  changes to it. A project that is open already has one way into hosting,
  `App::host_once_read`: take the `Hold`, read the log other windows stored,
  then host, and wait while that read failed. A host refuses entries of its
  own user it doesn't know when a guest sends them back. The app looks for a
  `host.state` as it starts, when a project opens (the `Hold` comes before
  the read there too) and when it takes in the log of another window.

### 3.2 Module system (`crates/module`)

A `Module` names four `DataSection` types (`PersistentData`
saved and undone, `PersistentUserData` saved per user and never undone,
`SessionData` in memory per session, `SharedData` in memory and meant for
other users), a UUID and a `version()`. A `DataSection` has an `Args` type
and `apply(&mut self, args)`, documented as deterministic and infallible.
`check(args)`, which takes everything by default, is asked only for args of
another peer. It refuses what no app writes and what would make others grow.
The app has seven modules: `ModelingModule`
(`crates/modeling-module/src/lib.rs`), `AssemblyModule`
(`crates/assembly-module/src/lib.rs`) and `DrawingModule`
(`crates/drawing-module/src/lib.rs`, `docs/specs/drawings.md`) make documents. `MaterialsModule`
(`crates/materials/src/lib.rs`), the render setup of a document
(`RenderSetupModule`, `crates/render-setup/src/lib.rs`), its comments
(`AnnotationsModule`, `crates/annotations/src/lib.rs`) and what a project
says about itself (`ProjectInfoModule`, `crates/project-info/src/lib.rs`)
hold data beside them at ids fixed by their purpose
(`crates/project/src/fixed.rs`), like the Branches module `project`
registers itself. The project info is one project wide data without a
document, read with `project_info::info` and written with
`project_info::set_description`, `add_tags` and `remove_tag`. The first
write creates the data with `EnsureData` in an entry of its own, so two
windows that each write first fill the same data and Undo never takes the
other's text along (`docs/specs/saved-format.md` section 17). `modules::registry`
(`crates/modules/src/lib.rs`) registers them, those of a Part, an Assembly,
the materials and the render setup with their field writes, and the app, its web worker and the
tests that need them call it. The
module crates' own tests register what they use, and `model-cache` takes
the registry from its caller. A drawing keeps only `PersistentData`, its
sheets with what is on them. What the other two keep where:

- `PersistentData`: the steps, body names and materials, parameters and units of a part
  (`persistent_data.rs`), the instances, joints and inline parts of an
  assembly (`Assembly`, `assembly.rs`), the materials of a project
  (`Library`, `crates/materials/src/library.rs`).
- `PersistentUserData`: the camera, the sections, and the shown steps and
  hidden parts of a part (`persistent_user_data.rs`), or the hidden
  instances of an assembly and parts hidden inside them
  (`AssemblyUserData`, `user_data.rs`).
- `SessionData`: the draft and the sketch pattern, polygon, fillet and text
  drafts, the rollback bar, the active sketch and tool and the session's
  copy of the visibility of a part (`session_data.rs`), the draft, the live
  drag, the animated joints and hidden instances of an assembly
  (`AssemblySession`, `session.rs`).
- `SharedData`: the drafts others in a live session have open in a part or
  an assembly (`shared_data.rs` in both modules), which the app writes from
  what the session brings and only the view reads. The Materials module's
  `NoMaterialState` serves for its user, session and shared data.

**The material library.** One data per project without an owner document,
at the id `fixed::fixed_id` derives from the project's root and the purpose
`material library`, so every peer and every copy of the project names the
same library (`docs/specs/materials.md` section 2,
`docs/specs/saved-format.md` sections 14.6 and 15). It does not exist until
the first material is used: `materials::plan_use` and `plan_add`
(`crates/materials/src/write.rs`) write `EnsureData` in the entry of
every add (`push_add` there, also for a copy from another project), in the
library's own undo scope, which no tab undoes. Edits and
deletes go in the scope of the tab they were made in. A built in material
(`crates/materials/src/built_in.rs`) is copied in on use with its built in
values, so a project never reads the app's list again. Each `Edit` sets one
field, and the module's field writes (`crates/materials/src/fields.rs`)
name it `["<material id>", "<field>"]`, so two writers of one field open a
review item and writers of different fields merge. A Part stores the
material of each body by `BodyId` beside its body names (`body_materials`,
`SetBodyMaterial`), and the modeling module's field writes
(`crates/modeling-module/src/fields.rs`) name it `["body_material", <id>]`.
A body without its own entry takes the material of the body it came from,
which the walk records for every new body (`Origins::came_from`,
`crates/modeling-module/src/body.rs`) and which crosses to the worker with
the built model. A Delete clears the material from every Part in the same
change (`plan_clear_material`). `materials::of_bodies` and `of_solids`
(`crates/materials/src/bodies.rs`) resolve the bodies of a built model
against the library, in the order its mesh or its shape holds them. An
assembly numbers its bodies part by part at every depth
(`BuiltModel::leaves`, `crates/modeling-module/src/occurrence.rs`), hidden
ones included, so showing or hiding a part renumbers no body, and each
part resolves through the data its `Occurrence` names. The view and the
thumbnails draw with them. No build and no mesh reads a material, so a
change of one walks and meshes nothing. The Material dialog
(`crates/part-workspace/src/material_dialog.rs`, drawn by
`material_view.rs`) holds what it changed as a `materials::MaterialDraft`
(`crates/materials/src/draft.rs`), which writes nothing before Accept. The
draft gives the library and the Part as Accept leaves them
(`materials::Preview`), the workspace resolves the bodies against those and
hands the view a `MaterialPreview` through the inbox, which `RenderNode`
draws in place of the project's materials. Accept writes two entries, the
materials added or first used in the scope of the library
(`Context::commit_in`), the rest in that of the Part. Measure takes the
density of each solid from the workspace of its tab
(`workspace_kit::materials`) and multiplies it with the volume it holds.

**The render setup.** `RenderSetup` (`crates/render-setup/src/data.rs`)
holds the named views of one document in its persistent data, created by
`EnsureData` in an entry of its own scope on the first saved view, and again
when only a merge made it (`Project::keeps_data`,
`crates/project/src/kept.rs`, which the comments ask too), while
each view change is a transaction on it written into the tab's scope, so
the tab's Undo takes it (`render_setup::plan_save`, `plan_change`). A view
stores the camera, the free area it was saved in and a `KindView`: JSON the
module of the document's primary data writes and recalls through its
`ViewKind` (`crates/modeling-module/src/view_state.rs`,
`crates/assembly-module/src/view_state.rs`), so `render-setup` names no
kind. A recall is user state, and session state for the exploded view of an
Assembly. The model cache never reads the render
setup, so a view change builds nothing. `FieldWrites` names a view's
content and name as fields, and a delete competes with both. The data keeps
what a deleted view held, so a choice in the review can bring it back.
`kind_view` reads the views ever saved from the project's log, so what a
recall copied into the user's data is stored as what it copies.
Both workspaces show the views through `workspace_kit::views::Views` (the
`Save view` entry, their rows in the Views panel and the row menu), which writes the
changes into the tab's scope and hands a recall's user changes back to the
workspace, since a Part also mirrors shown steps and parts in its session.
The camera of a view is `ModelingViewportState::named_view`, whose frame
keeps the lens shift by having the target at its center. A recall goes
through `recall_view`, which draws the same picture in a window of the same
size whose free area still holds the frame, else fits the frame into the
free area now, keeping the view's height in the world and zooming out only.

**The comments.** `Annotations` (`crates/annotations/src/data.rs`) holds the
threads of one document in its persistent data. Its first change creates it
with `EnsureData`, and that entry and every change lie in the data's own
scope, so no tab's Undo reaches a comment and none clears a Redo
(`annotations::plan_change`). A pin stores a `TopoRef` and a point in the
frame of its part, and `PartPins` (`crates/annotations/src/look_up.rs`)
finds it in the model the cache holds, never saving the result. On a placed
part `AssemblyPins` (`crates/annotations/src/placed.rs`) follows the
placements the pin names through the occurrences of the shown assembly and
asks `PartPins` of the part's own model, once per model, so a part that only
moves is not asked again. `PartPins` refuses a name whose step is deleted or
suppressed, which the names of a finished model alone would repair onto
another step's face. `NameRegistry::repairs` gathers the candidates for lost
names once per model. The model cache never
reads the comments, so writing one builds nothing. Duplicating a document
points the pins at the copy through `RemapReferences`. A part moved to its
own document leaves its threads behind, so a tab reads those about its data
from every annotations data (`annotations::threads_about`), also from one no
document owns since Undo took the move back, and writes an answer where its
thread is (`plan_change_in`). Answers that stand on another branch only are
found in the log (`annotations::answers_elsewhere`), which `Comments::sync`
reads when the log grew, and `Request::OpenBranch` goes there. For a part edited in place the part's own model
decides whether a pin is found, and the model of the placement where it
shows. `look_up/counterpart.rs` finds the face of one in the other by its name.

**The draft engine.** `module::draft::Draft<I>` (`crates/module/src/draft.rs`)
is an item open in its dialog with its own undo: the item, where it comes
from (`Origin::New` with a place, or `Origin::Edit` with the edits Accept
commits), whether it previews, and its checkpoints. It edits, checkpoints,
undoes, redoes, reverts and rebases onto the committed item. The item type
implements `Drafted`: how an edit applies and supersedes another, what a
checkpoint holds, what a rebase takes from the committed item and which
edits settle the item after a rebase onto another one than its edits were
made on (`settle`, which solves a sketch). The Part drafts a `Step`, the
Assembly a `DraftItem`. The engine derives its serialized form, which a new
kind uses as it is. The Part and the Assembly
keep the shape recovery files written before the engine hold
(`crates/cadara/tests/data/recovery/four-drafts`) and write their drafts
through `saved_draft.rs` instead.

**Tools without UI.** A dialog's rules live in its module as a tool that
reads the data and the open draft and returns what each action writes:
`module::tool::Writes` (`crates/module/src/tool.rs`), persistent and
session changes in the order they apply, which the caller records on one
`ChangeBuilder`. `Batches` says which edits undo together. The dialog, a
test and an outside program drive the same tool and write the same
changes. What a dialog keeps beside its draft between actions (the batch
of the last edit, a pending End face, a chosen joint axis) is a small
struct its caller holds. The step tool is in section 3.3, the assembly
tool in section 3.4 and the tool of a drawing in section 3.8.

`Writes` carries the persistent and session changes of the one data the
tool reads. It carries no attachment (the image of a Reference Image or
the file of an Import is added by the app with `Project::add_attachment`),
no user state (`Context::commit_user_state`) and no change to another data
or document. A tool that needs one of these extends `Writes` first. The
parameters of an Assembly do: a rename or a deletion also rewrites the
parts made in it, so their tool returns `HostWrites`
(`crates/assembly-module/src/tool/host.rs`), changes to the assembly and to
its own parts in the order they apply, which record themselves on one
`ChangeBuilder`. Making, deleting and moving out an inline part changes
documents and stays a function of `assembly-module` that records on the
builder it is given (`new_inline_part`, `delete_inline_part`,
`move_to_own_document`).

What goes in a tool: a rule that reads only the data, the draft, the
dialog's struct and the references it is given, with the texts of its
refusals and blockers. What stays in the app: reading the view's picks
into references (a face, a region, a snap), what a pick does to the view's
own selection, hover, camera and picking mode, and the shell's notices and
tabs. The Profiles field of Extrude shows the split: the app keeps the kind
picked last in the view's selection and drops the other
(`crates/part-workspace/src/selection.rs`), then `extrude::take_faces` or
`take_regions` decides what the references do to the draft.

### 3.3 Modeling module (`crates/modeling-module`)

Owns what a part is and how it builds.

**Steps and transactions.** `PersistentData`
(`src/persistent_data.rs`) is a list of `Step`s (id, name,
`ModelingOperation`, part number, typed expressions, suppressed flag),
body names, parameters and units. `ModelingOperation` (`src/operation.rs`)
has these kinds: Sketch, Extrude, Fillet, Chamfer, Datum, Hole, Shell, Revolve,
Sweep, Loft, Pattern, Move, ReferenceImage, Import, Combine, Coil, Gear, Rib,
Draft, DeleteFace, OffsetFace, Thicken, Lid, ContourFlange,
Flange, ConvertToSheet, Split, Scale, Thread, MoveFace.
`ModelingTransaction`
(`src/persistent_data/transaction.rs`) creates, deletes, renames, reorders,
suppresses and edits steps, sets expressions and parameters, and replaces
references. An edit carries a `ModelingChange` that each operation applies
to itself (`Operation::apply_change`).
Expressions of one walk share a `Values` table
(`src/expression/values.rs`), which works each parameter out once, without
recursion.

**Drafts.** An open dialog is a `Draft`, the engine of section 3.2 over a
`Step`, in `SessionData` (`src/session_data.rs`): the step as edited, where
it splices in (`Splice::Insert` or `Replace`), whether it previews, and its
own undo checkpoints. `StepDraft::accept` turns it into the persistent
transactions of one undo step, and `src/saved_draft.rs` gives its
serialized form. Sketch pattern, polygon, fillet, move and text dialogs are
sub drafts (`PatternDraft`, `PolygonDraft`, `FilletDraft`, `TransformDraft`,
`TextDraft`). Specs:
`docs/specs/sketch.md`, `docs/specs/background-rebuild.md`.

**The step tool.** `StepTool` (`src/tool.rs`, section 3.2) is the step
dialog without UI, kept beside its caller's `StepDialog`: opening a new or
committed step, its part number, edits and typed expressions as undo
batches, the value a typed text stands for or why the dialog refuses it
(`StepTool::evaluate`), the status of the draft's step, Accept, Cancel and
Undo inside the draft.

**The inputs of a step.** `src/tool/<kind>.rs` holds what a dialog of one
kind does without a UI, as its `impl Kind` (`src/tool/kind.rs`): its inputs
and their hints, what Accept still waits for, how a reference enters the
step and how an input is emptied, its switches, what a new step starts with
and how the first picks size it. A switch is a choice that takes nothing but
its value, as `RibSwitch::Side`, and sets that value, so setting it twice is
setting it once. What changing one input or number does to the others are
functions beside it. `src/tool/inputs.rs` has one table of the kinds, at
`kinds!`, from which a macro makes `StepInput` and `StepSwitch`, an input
and a switch of any kind, and what asks a step of any kind, without a
catch-all arm. The hints are in `texts/en/inputs.ftl`. The Part dialogs and
the assistant commands of `design-tools` build their steps with these
functions. `NewDraft` (`design-tools/src/part_edit/dialog.rs`) fills a new
step for a command the way its dialog does: the start values, the picks, the
size they give, the switches, then the typed numbers. Reading the view's
picks into references stays in `crates/part-workspace/src/selection.rs`
(section 3.8), and turning a button of a dialog into the switch it sets in
`switches.rs` there.
`src/tool/sizes.rs` and `src/tool/last_sizes.rs` size a new step from the
part and from the sizes accepted last. Tests: `tests/step_tools/`, where
`every_input.rs` fills and empties every input and sets every switch of
every kind, and `tests/<kind>_tool.rs` for the longer ones.

`src/tool/expressions.rs` types a formula into an input and
`src/tool/sketch.rs` writes solved changes of a sketch, both into the open
draft or into the part.

**The tools of the tree and the panels.** The edits of a part outside a
step dialog are functions of the data, one file per concept beside the step
tool: `src/tool/steps.rs` (rename, suppress, delete), `folders.rs` (group,
ungroup, rename, and moving a row, with the steps it can't pass),
`bodies.rs` (rename, lay flat), `parameters.rs` (`ParameterTool`: save,
rename and delete, with the refusals of a name or value, which the panel of
an Assembly asks too) and `units.rs`. The Part workspace and the planners of
`design-tools` both call them and build no transaction of their own for
these edits, like the assistants' `change_parameter` in
`crates/cadara/src/assistants/design/edit.rs`. The tool stores a parameter
as older steps read it and writes no expression that is stored already. What differs on purpose is an argument or
stays with the caller: the workspace trims a typed name (`tool::typed_name`)
and asks before it deletes a step others use, a command writes names as given
and formulas in millimeters and degrees, and refuses what its host could not
check. Tests: `tests/part_tools.rs`,
`crates/cadara/tests/part_commands.rs`, which makes each edit both ways and
compares the transactions, and
`crates/part-workspace/tests/transactions.rs`, which fails when the
workspace builds one itself, or a change of a sketch, or writes the open
draft without a tool.

**The tools of a sketch.** What the tools that modify a sketch decide
without the view are functions over a `Sketch`, one file per tool beside the
step tool: `src/tool/sketch_pattern.rs` (Mirror, Linear, Circular and
Offset: which curves, lines and points they take, what is missing, their
sides, what is too large), `sketch_fillet.rs` (Fillet and Chamfer: their
corners, sizes and what they own), `sketch_transform.rs` (Move and its
copies, or why it refuses), `sketch_polygon.rs`, `sketch_text.rs`,
`sketch_projection.rs`, `sketch_curves.rs` (construction lines, and the
radius of a circle nothing holds) and `sketch_delete.rs` (what goes along
with a delete and how an edit names its losses). `sketch_names.rs` gives
them the names of curves, patterns and constraints and holds the texts of
`texts/en/sketch.ftl`. They read and change the values of the sub drafts and
return `SketchChange`s, which `sketch_commit::solve_edit` solves. The
drawing tools and drags of the view build theirs from the pointer
(`crates/modeling-workspace/src/viewport/sketch_mode.rs`, `point_drag.rs`,
`curve_drag.rs`), and `crates/modeling-workspace/tests/transactions.rs`
names each file that does and why. What a command draws too lies in
`src/operation/`: the outline of a slot in `sketch_slot.rs`, the sizes of a
rectangle in `sketch_rectangle.rs`, a polygon in `sketch_polygon.rs`. The
dialogs of the Part workspace add the picks of the view, the handles and the
preview in the draft. The planners of `design-tools`
(`src/sketch_edit/pattern.rs`, `corner.rs`, `modify.rs`, `text.rs` and
`project.rs`) call the same functions, with ids made from the seed of the
operation, and refuse what the dialogs refuse. What differs on purpose stays
with the caller. A command words a refusal with the id of the item, reports
what it removed as ids, keeps the shape when it solves, so it can refuse an
edit the dialog takes, and refuses a sketch of more than `MOST_CURVES`
curves before it copies any (`src/sketch_edit/size.rs`). The check of the
placements (`src/part_edit/placements.rs`) asks the same file when a
parameter or an override changes the count of a pattern. A new text of a
command starts left aligned and not turned, the dialog takes both from the
click. A driven dimension of a command places its label itself. `resize` has
no dialog, a user drags the circle. Tests:
`crates/design-tools/tests/sketch_modify.rs` and
`crates/cadara/tests/sketch_commands.rs`, which makes each other kind of
edit in the dialog and by a command and compares the sketches.

**The walk.** `PersistentData::build*` (`src/walk.rs`, with
`src/walk/*.rs`) replays the steps into a `BuiltModel`
(`src/built_model.rs`): the shape, named subshapes (`NameRegistry`),
errors, warnings, notes and lost picks per step, sketch frames and solved
sketches, datum frames with the points their planes are drawn out to, datum
axes (`datum_axes`) and points (`datum_points`), images, the side each To
next extrude landed on, bodies and a draft preview. A `Plan` lists the steps
to apply (`Plan::until` stops at the rollback bar, `Plan::drafted` splices
the draft in and stops after it, `Role::Trial` builds a hidden draft aside
only for its errors). One `WalkState` holds the whole model as one compound
`body`, the name registry, the bodies, errors, warnings, notes, lost picks
and a snapshot of the body after every step. `WalkState::apply` checks a step's inputs and
halts, dispatches to `walk/<kind>.rs`, then names what the operation left
unnamed. Operations that add material go through `fuse_into_body`, which
fuses only with the solids it touches, follows kernel history, then merges
coplanar faces with `unify_same_domain` and remaps names through it.
`checked_boolean` judges every boolean of the walk, by the `Check` of a Coil
or by `Sound`, and retries it with a fuzzy value. The merge shapes the
names, so it belongs to the compatibility promise as much as the solver
does. The kernel doesn't compare the solids of one argument with each other,
so touching ones keep the wall between them. A step with
`Step::joins_touching` gives each solid as an argument of its own, one saved
before that flag gives them as one, since the two ways name faces and edges
differently. `src/walk/touching.rs` checks the merged result and its volume
against what the solids and the tool fill together, and takes the other way
when the first is unsound. `subtract_from_body` cuts touching solids as one
argument and each on its own only when that check fails, or when the tool is so
small that the rounding of the solids could hide a missed one. The check measures
with `Shape::measures`, since `Shape::volume` can be off by 1% on a twisted
sweep. A tool that touches one body only along a line of a round face, which
the kernel often gets wrong, goes through `src/walk/line_contact.rs`. It judges
the fuse the same way, looks for crossings near the tool and, on a bad result,
fuses the tool again a tiny step off the line, unless that would open a flat
contact. The Join of a Combine does the same through `src/walk/join.rs`, tool by
tool when it has several. A Pattern copies what its features changed. For touching
bodies `touching::changes` can't trust a plain cut, which can put the wall or a
whole body into both sides. It drops the pieces that lie inside the other
state, found by points inside each piece, and what is left has to explain how
the volume changed, measured against the size of the feature. A saved Pattern
keeps the plain cuts, and the names they gave, where its result is the same.
Failures are data: `WalkState::fail` pushes a `StepError`.

**The walk cache.** `WalkCache` (`src/walk/cache.rs`) keeps one chain of
`Link`s per part: for each step of the part's last walk, the resolved step,
its input error, whether it was the previewed draft, which attachments it
read, for a Fillet or Chamfer the picks of later steps that keep pieces of a
cut edge (`later_picks` in `src/dependencies.rs`, `naming.md` section 21),
whether it took the length of its tool from the coarser triangles of a very
large body, which a later pattern of it can't copy (`patterned_reaches`),
and the full walk state after it (`Link::after`, so memory per open
part grows with steps times model size). `Walking::resume` restores the
state after the longest prefix whose links match the planned steps by
equality of the resolved `Step` but its name and the texts of its expressions,
whose values are in the operation (`Step::applies_like`), and those flags,
the reserved part numbers and the suppressed steps. A walk takes the names of
steps and bodies for its messages from `Names` (`src/walk/given_names.rs`),
which notes what it read, and after each step the texts of its messages are
searched for step names as well, so one taken some other way counts too. A link holds while the names its messages read up
to there are the same. A walk that read any says so
(`ProjectInputs::names_read`). `WalkedStep` (`src/inputs.rs`, a hash of the
values of a step and the steps before it) does not decide reuse: it names a
step for Stop, halts and progress. When a walk goes past the reused prefix,
or ends inside the chain before its last link, it first deep copies every
shape (`WalkState::copy_shapes`), so it changes no shape a saved link or a
built model holds. The chain also keeps the pairs of solids its walk found
not to overlap each other (`Overlaps`, `src/walk/overlaps.rs`), which a
resumed walk carries to its copies, so a boolean tests again only the
pairs found overlapping and those holding a solid that changed. One walk
at a time keeps its steps in the chain: it holds a lock
(`WalkCache::walking`) from its start until its result is triangulated, and
only then replaces the chain. A build that finds the lock taken, for example
the `Built`, `Shown` and `BeforeDraft` builds of one part with a draft open,
walks beside it (`WalkCache::join`, `Walking::resume_beside`) and keeps
nothing. It takes the steps it shares with the chain as a deep copy. When
the running walk shares more steps with it, compared by their `WalkedStep`,
it waits until that walk has them and gets a deep copy of the state after
the last shared one (`Ahead`, `Walking::walked`), checked against its own
steps like a link. Once the running walk has the shared steps, it waits no
longer than they took to walk and then walks them itself, so a walk stuck in
a later step makes another at most that much later. While it waits it names
the step the running walk is on as the one walked
(`ProjectInputs::walking`), so Stop finds that step also once the running
walk belongs to a closed draft. When the running walk ends or panics, the
walks waiting for it go on from the chain. The running walk waits for a walk
beside it only while that one copies shapes of the chain it replaces, so
they can't deadlock.

**Volumes in the walk.** Every boolean is judged by the volume of what it
made, and most faces of a body stay the same from step to step. So one walk
measures each face once (`FaceVolumes` of `occara`, in `WalkState::volumes`)
and sums the shares of a body's faces anew each time it asks for a volume,
which keeps rounding from adding up over steps. A share is measured until it
settles, like `Shape::measures`, since the kernel's fixed points per face are a
percent off where a cut runs along the wire of a coil, more than a sound
boolean may be off. It holds the face's volume and area vector from a point of
its own, so it moves without error to the middle of the body. A face whose
edges got other curves is measured again. Where the sum is only rounding or a
face can't be measured alone, the kernel measures the whole shape. The
shares end with the walk, and a walk that goes past steps it reuses works on
copies, so it measures every face of the body once more.

**Inputs from outside.** `ProjectInputs` (`src/inputs.rs`) is a trait: the
project's attachments, the clock, a hook naming the step being walked, and
the halt list that lets the cache leave out a stopped step. The clock
bounds how long the walk spends explaining a failed fillet or chamfer
(`DIAGNOSIS_TIME`), so the text of such an error can differ between a fast
and a slow machine. Errors are not saved, so this touches no file.

**Bounds of a build.** A build counts what it is asked for before it starts
and fails that one step, joint or instance with a reason past a bound:
`MAX_COUNT` of a Pattern, `MAX_TURNS` of a Coil and `MAX_CROSSINGS` of a
sketch's regions here, `MAX_FACES` and `joint_solver::MAX_WORK` in
`assembly-module`. Nothing they decide is saved, so they can move, or differ
on the web as `MAX_FACES` does, without a new module version. One operation of
the kernel can't be counted ahead, Stop ends its build.

**Topological names.** A pick is stored as a `TopoRef`
(`src/topo/name.rs`): a `TopoName` (the step that made the subshape, its
kind, a `NameTag` saying why it exists, and parent names), a selector, a
`Fingerprint` (centroid, size, surface or curve type) and the names of its
neighbors. Names never hold B-Rep indices or coordinates. `NameRegistry`
(`src/topo/registry.rs`) maps names to live subshapes during the walk,
follows kernel history (`apply_history`), names what no rule names
(`name_unnamed`) and resolves stored refs, repairing by neighbors or
fingerprint and reporting when it did (`repaired_by_neighbors`,
`found_by_fingerprint`). A new pick's selector also holds where it lay
(`RefSelector::Near`, `src/topo/place.rs`), which keeps its repair there. A picked body is stored as a `BodyId`, and a piece
of a cut body with a `PieceMark` on its step (`src/body.rs`), which tells it
from the other pieces. A front end gets the marks with the edits of a draft
from `StepTool::marked_edits` and for a new step from
`BuiltModel::piece_mark`. A name that counts holes, pieces or edges can go to
another subshape while it still resolves. `alike` gives those that share it but
for an order and `holes` the axes of the holes of a step, by which a dimension of
a drawing tells whether it is still on the same one. Spec:
`docs/specs/naming.md`. A built model holds
them as `ModelNames` (`src/model_names.rs`), which reads like a
`NameRegistry`. A model placing others makes its names from theirs when
something first reads them, so a drag, which builds a model per frame, does
not name every face of every instance each time. What a frame does read
asks for one instance (`ModelNames::beside`).

**Sketches and the solver.** A `Sketch` (`src/operation/sketch.rs`) stores
points with solved positions, entities, constraints, construction ids,
automatic constraints, dimension placements, driven dimensions, and the
patterns, polygons and fillets that own generated geometry. A projected
edge is stored as a reference alone, so it and its pattern copies have
geometry only in the sketch the walk resolved or the view shows
(`src/operation/sketch_projection.rs`). Positions are
stored already solved: the UI commits the moves that
`src/operation/sketch_commit.rs` solves (`solve_edit`, with
`sketch_solve::solve_sketch`, `solve_typed` and `typed_moves` from
`src/operation/sketch_solve.rs`). `sketch_commit.rs` also decides what a
typed value, a driven dimension and added constraints write, or why the
sketch refuses them (`set_dimension_value`, `drive_dimension`,
`driven_dimension`, `add_constraints`), and the app only turns a refusal
into its notice. The walk solves again only when a sketch
has projections or expressions or was merged from edits made apart
(`Step::solves_in_walk`,
`src/persistent_data/expressions.rs`), and `apply` itself solves when a
dimension expression turns plain (`settle_plain_expressions`, calling
`converged_moves`). `Sketch::apply_change` keeps generated geometry in line
with its owner. `sketch_solve.rs` maps a sketch onto
`sketch_solver::System` (`crates/sketch-solver/src/system.rs`), a
Levenberg-Marquardt solver with numeric Jacobians (`jacobian.rs`), rank
analysis for what is defined (`rank.rs`) and a conflict search with a fixed
work budget (`conflicts.rs`). Both judge by exact derivatives (`Dual` in
`real.rs`), since the rounding of numeric ones can make a constraint that
repeats another look new. A solve counts the multiplications its
structure asks for (`work.rs`) and ends as `SolveStatus::TooLarge` past
`MAX_WORK`, leaving the sketch as it was. A drag solves the same system on every
pointer move with another target, so `DragSolver` (`sketch_solve.rs`), which
the drag of the view holds, keeps the translated system and a `Plan`
(`plan.rs`) with its structure and factorization order. A `Plan` gives the
bits and the status of `System::solve`, which `crates/sketch-solver/tests/plan.rs` checks,
and saved changes replay through `System::solve` alone, whose bits
`tests/recorded_bits.rs` holds for every constraint kind. Profiles and
regions come from `src/profile.rs`. A spline's pieces come from
`src/free_curve.rs`, worked out from its points and arms whenever a profile
is built, their crossings from `src/curve_crossings.rs`, and its edits from
`src/operation/sketch_spline.rs`. `src/operation/sketch_curves.rs` hands
splines, projected curves and ellipses to the solver as curves
(`crates/sketch-solver/src/curve.rs`), which computes the place of one that a
point or another curve is held against as a point of the system. Its search
runs in plain numbers, so the derivatives of such a place are difference
quotients (`Real::lifted`). The walk turns a projected edge into a
line, circle, arc or ellipse where it is one (`src/walk/sketch.rs`, `recognize`),
else into the same cubic pieces (`src/walk/projected_curve.rs`,
`SketchEntity::Curve`). The geometry of ellipses is in `src/oval.rs`. `src/moved_curve.rs`
moves splines, projected curves and ellipses to their side for Offset. A text
is stored as its words on a line, arc or spline
(`src/operation/text_path.rs`), and
`src/operation/sketch_text.rs` places the outlines `sketch-text` makes of them
whenever a profile is built or the view draws. Specs: `docs/specs/sketch.md`,
`drag-constrain.md`, `sketch-splines.md`, `sketch-ellipses.md`, `sketch-text.md`, `sketch-patterns.md`,
`sketch-polygons.md`, `sketch-fillets.md`, `sketch-offset.md`,
`sketch-transform.md`.

**Transfer.** `src/transfer.rs` writes built models as kernel compounds
plus JSON, so the web worker can hand them to the page with shared
subshapes kept shared. It writes several messages in a row: a model names the
sources of its occurrences in the messages before its own. A model placing
others is written without a shape and names of its own, which the reader
makes of theirs. `Crossed` notes on each side, without keeping them alive,
the models that crossed under the one id each keeps. A `Writer::beside`
names those the reader still holds (`Held`) by id instead of writing them,
and `Reader::take` takes a model that comes again from the ones still alive.
`Reader::take_sharing` also puts models the page already holds in the place of
those a worker built again, so every state of an assembly shares its parts,
and notes them under the new id. The kernel writes and reads the triangles of
a shape one number at a time, which took most of a transfer, so
`Shape::write_binary` (`crates/occara/cpp/binary.cpp`) puts them behind the
kernel's bytes as one block, with a flag in front that says whether they
follow. The page needs them: without triangles the bounding box of a rounded
body takes seconds.

### 3.4 Assembly module (`crates/assembly-module`)

`Assembly` (`src/assembly.rs`) holds instances (a placement and a target,
a part, one body of it, or an inline part), joints, patterns, inline parts
and a parameter table (the `Parameters` type of the modeling module). An
instance may hold overrides of its part's parameters, by
`Parameter::id`, which `Sources::built` passes to the build of its part.
When that build has errors, the assembly build also asks for the part
with its own values and records in `BuiltAssembly::override_failures`
the first step that fails only with the overrides, and in
`position_failures` the joints that fail only with the positions of a
flexible instance, also inside one placed in it, which the Parts panel and
the dialog show without building.
Instances, joints and patterns keep the numbers typed as expressions beside their
values (`src/number.rs`, `Numbered`), and the build resolves them against
the table before it places and joins, recording what can't resolve in
`input_errors`.
`AssemblySession` (`src/session.rs`) holds the assembly draft (Insert,
Move, Joint, Pattern, Motion link dialogs), the engine of section 3.2 over a `DraftItem` with
whether only the part's parameters show (`AssemblyDraft`, serialized
through `src/saved_draft.rs`), the live drag, the animated
joints, the hidden instances and the parts hidden inside them. `ItemTool` (`src/tool.rs`, section 3.2) is
the Insert, Move, Joint, Pattern and Motion link dialogs without UI: opening, edits as undo
batches, Accept, Cancel, Undo inside the draft and what the build said
about the drafted item. `src/tool/joint.rs` holds the Joint's inputs
beside its caller's `JointDialog`: a new joint seeded from two selected
parts, snap picks with the refusal of a second snap on the same part, the
axis following the second snap until chosen, the type with its default
name, Flip and what blocks Accept, and `src/tool/motion_link.rs` those of
the Motion link. `src/tool/numbers.rs` says what a value of a dialog's
number or of a drag writes and why a limit or a tilt is refused. Reading
the typed text and its unit stays in `crates/assembly-workspace/src/dialogs.rs`.
`ItemTool::edit` writes any value it is given. Tests:
`tests/joint_tool.rs` and `tests/motion_link_tool.rs`. `src/tool/pattern.rs` holds the same for a
pattern beside its caller's `PatternDialog` (`tests/pattern_tool.rs`), and
`src/tool/copies.rs` the edits leaving copies out, taking them out as
instances under their own ids and breaking a pattern up
(`tests/copies.rs`). `src/removal.rs` finds what goes with a deleted part or
pattern, for the question and for the edits. A joint names only the id of
its copy, so it computes the ids the patterns could give at any count to
find joints whose copy is not placed now (`tests/removal.rs`).

Every other edit of an assembly is a tool too, so the Assembly workspace and
`design-tools` call the same function: `ItemTool::rename` and
`ItemTool::remove` for any item (`ItemId`), `src/tool/insert.rs`,
`src/tool/overrides.rs` (`OverrideTool`, the parameters an instance sets for
itself, written as only those that changed), `src/tool/positions.rs` (the joints inside a flexible instance, and
`moving_joints`, the list of them the dialog and the commands show) and
`src/tool/parameters.rs` (`ParameterTool`, which also reaches the parts made
in the assembly). `src/tool/part_parameters.rs` (`PartParameterTool`) is the
other direction: it wraps the part's `ParameterTool` and reaches the values
that placements set for a part made in the assembly, which follow a rename
and a deletion and refuse a name they read from the assembly. The Part
workspace saves its parameters through it. Four rules stand elsewhere: where a drag leaves a part or a
joint is worked out in `crates/assembly-workspace/src/drag.rs`, that a placement
without moving joints stays rigid in its `src/positions.rs`, whether a typed
parameter name is free and valid in `workspace_kit::parameters::edit_error`, and
grounding, units, Solve together and the switch of a flexible instance are
methods of `Assembly` and `BuiltAssembly`.
`crates/assembly-workspace/tests/no_own_transactions.rs`
reads the sources of the workspace and fails on a transaction built there
(only `src/undo_names.rs` names them, to say what Undo does),
`tests/edit_tools.rs` drives the tools, and
`crates/cadara/tests/assembly_edits_match.rs` makes the same edit in the
workspace and from a command and compares what they write. The bounds of a
command (its units, sizes and counts, no formula it would drop) are checks
of `design-commands` and `design-tools`, not of the tools.

What fails or is found by position in the assembly itself also lies on its model
(`BuiltModel::faults`, `crates/modeling-module/src/assembly_fault.rs`), as an outer
assembly and a drawing get only the model. `workspace_kit::wrongs` goes through a
model and all it places and returns the failed steps, warnings, damaged files and
faults. The exports, drawings and Parts rows match every kind it returns, so a new
kind does not compile until each of them says something or leaves it out on purpose.
An export passes the parts checked in its dialog and `Hidden::Picked`, so it is told
about the same models `workspace_kit::export` writes, `Occurrence::shown_source` below
the top.

`Assembly::build_shown` (`src/build.rs`)
splices the draft, the drag and the animated joints in, places every
instance, then applies joints in list order (`BuildState::join`): a joint between two
groups moves the ungrounded group onto the other, and only a joint inside
one group (a loop) is solved. `src/linkage.rs` turns a loop into bodies,
joint values and closing joints for `src/mechanism.rs`. A Planar joint
becomes three bodies on each other, two slides and a turn, and a Ball the
three parts of a turn vector, whose limits count as equations while it
stands at them. The mechanism knows no shapes and gives the same bits on every platform. `src/together.rs` closes
the loop with it within the limits of all joints and finds which joints
keep one open. It goes there in small steps from where the parts stood, so
the loop never folds over to its other side, and `src/build.rs` remembers
the last loops that stayed open (`OPEN`), so a drag elsewhere doesn't search
them again. That needs every joint to have `Joint::together`. One joint
saved without it leaves the assembly to the Levenberg-Marquardt pose solver
of before (`src/joint_solver.rs`), so saved parts stay where they were.
Motion links (`src/motion_link.rs`) are applied after all joints, in list
order. Each adds one equation (`mechanism::Tie`) between two joint values, and
the joints it links count as one loop, so drags, limits and freedoms take
them in without a case of their own. An applied joint keeps the angle a link
gave it, since a part's place doesn't tell whole turns.
`src/gears.rs` reads the gears two linked joints turn from
`BuiltModel::gears`, where a part's walk lists each Gear step with its
resolved numbers and frame, and works out the ratio, the direction, the
turn that interlocks the teeth and what keeps them from meshing. The
Motion link's tool stores the result in the link alone, so nothing past
Accept knows of gears. A
joint that fails is recorded as an error and
moves nothing, so its part stays at its stored placement. Accept of a joint
stores the placements and joint values its build shows, and Accept of a move
and the drop of a drag the placements of the parts they took along
(`src/kept.rs`).
`src/freedom.rs`
says what a part may still do, where a part a loop over a copy holds to
another one counts as fixed, and a copy the same about the axis where it
lies, so a drag of a copy edits the joint of its part, whose point it pulls
(`BuiltAssembly::pulled`). `src/held.rs` says which expressions the other
joints of a loop hold off their value. Each is found once per build when a
view asks. A part on a loop drags
by `LinkageDrag` (`src/linkage.rs`): the mechanism moves the values
toward the cursor and closes the loop after each small step. The drag stores the
values, so the build has no loop left to solve. After the joints
`BuildState::fill` places the copies of each pattern (`src/pattern.rs`) in
list order from where the copied parts lie. A copy is an occurrence no
instance stands for: its id is a UUID v5 of the pattern, its place and the
copied part (`copy_id`), so hidden parts and selections keep naming it, its
`Occurrence::copy` names the instance and its number, and
`BuiltAssembly::copies` lists it with its pattern. A pattern filling holes
asks `like_holes` (`crates/modeling-module/src/holes.rs`) which walls of the
part share the step, size and side of the one its joint's snap lies in, by
their names without the index telling siblings apart, and names each copy
by its wall and the sketch point it is drilled at. The search runs once per
model, in the assembly build when a joint sits on something round, and is
kept in `BuiltModel::holes`, which a web worker sends along. A joint on a
copy waits until the pattern placing it is filled. From then on the parts
the pattern read (`BuildState::followed`) hold still like grounded ones, so
no later joint moves a part from under its copies, and the loop solver gets
them as grounded. What the session hides inside a placed assembly the build leaves
out last, after joints and patterns read the whole source: `Occurrence::drawn`
holds the source without it (`crates/modeling-module/src/occurrence.rs`),
shared between builds while something shows it, and everything that draws,
measures or exports reads `Occurrence::shown_source`. Sources are read through the `Sources`
trait, which the model cache implements so placed parts come from its
entries. It also hands out the attached files, from which the build takes the
color of each imported placement (`Occurrence::file_color`,
`operation::import::placement_colors`). A body gets its own from the Import
step (`Body::file_color`), and `materials::Resolved::look` chooses between
them and the material of the user.

An exploded view (`src/explosion.rs`, `docs/specs/assembly.md` section
12) is a list of steps, each moving parts along a line. Which one shows is
session state (`AssemblySession::exploded`). `build_shown` adds the shifts
of its steps as the last thing, so the view, picking, sections and meshes
show the parts apart without knowing about it, and keeps the real places in
`BuiltAssembly::together`. A view of a drawing shows one without the session:
`BuiltAssembly::apart` gives the parts where its steps leave them, with the way
each took. An occurrence's placement is only where a part
shows: what stores or exports a place reads `BuiltAssembly::placement`
(Ground in `src/assembly.rs`, `workspace-kit/src/export.rs`, Measure in
`workspace-kit/src/analysis/measure.rs`) or a build that ignores the
session (`ModelCache::built`). Tools that place parts or
compare places call `AssemblyWorkspace::put_together`
(`crates/assembly-workspace/src/explode.rs`) first. `src/tool/explode.rs`
holds the Explode dialog without UI: the step edits, the way a part leaves
its joint and the arrows of the open step. The workspace keeps those arrows
(`StepView`) until the draft or the built parts change. `src/tool/suggest.rs`
makes the guess `Suggest steps` fills the dialog with, from the boxes, joints
and real places of the placed parts. `Exploded::extent` says how much of the
view shows, up to a step in the dialog or an amount from the slider, which
`crates/assembly-workspace/src/slide.rs` commits to the session on every move
and frame of a play, so each position is a build of its own.
`BuiltAssembly::trails` holds the way the parts took in that build, so the
trail lines always end at the parts the view shows.

A flexible instance (`src/flexible.rs`) holds values for joints of the
assembly it places. `Assembly::flexed` puts them into a copy of that
assembly, and `Assembly::build_flexed`, with which the cache builds it, holds
these values while loops and motion links close, so joints without one
follow. Nothing past the build knows of it. `BuiltAssembly::inside` keeps the inner `BuiltAssembly` for
the drag, which moves inner joints with the same `freedom` and
`LinkageDrag`, in the inner assembly's coordinates
(`crates/assembly-workspace/src/placed.rs`). A value typed in the Positions
dialog goes through `Assembly::settled`, which solves the inner assembly as
the Joint dialog does, with the parts of the build at hand, once per typed
text on the UI thread, so the draft holds the values of the whole loop.

Joints around a flexible instance move its joints where they connect two
of its bodies (`src/opened.rs`). `BuildState::open_flexible` then adds the
parts its joints move as stands of their own (`Stand` in `src/linkage.rs`,
a placement without a shape), beside the instance, which stands for its
frame, and its joints and motion links to those of the outer assembly, the
links before any outer joint applies. Their ids derive from the instance's (`id_inside`), and `BuiltAssembly::part_at` and `joint_path`
translate between an id and the way of instances to it. Everything that
solves or drags works on stands, so it needs no case for them. After
solving, `pose_opened` places the parts of the inner build again where they
moved and gives its joints the angles the links counted. An instance held by one body only is not opened and stays one part.
A drag inside belongs to the outermost assembly that opens the instance
(`moving_part` in `crates/assembly-workspace/src/placed.rs`), and
`src/kept.rs` stores an inner joint as a position of the instance.

`Occurrence::document` keeps the
model as the document has it. `Occurrence::stored_reference` and
`placed_reference` carry the fingerprint of a snap between the two.
`Snap::frame_on` is the only reader of a stored snap's frame: it fixes the
frame to the inner part in a flexible instance and applies `Snap::turned`,
which `Assembly::switched` computes when an instance becomes flexible or
rigid.

A body instance is built by `select` (`src/build.rs`), which memoizes in a
process wide `static SELECTED: Mutex<Vec<…>>` so a body keeps the same
`Arc<BuiltModel>` while its part model lives. Identity based caches
downstream need that (the mesh cache's sources match by `Arc::ptr_eq`,
`crates/model-mesh/src/mesh_cache.rs`). Entries whose part
only `SELECTED` holds are pruned at the next call, and each body model is a
full clone of the part's `BuiltModel` with the shape replaced. It is a memo
for identity, not a second cache.

`src/interference.rs` checks placed `Piece`s, the instances of an assembly
or the bodies of a part, against each other: a broad phase sweeps their
placed bounding boxes, grown by the size gaps are listed below
(`near_pairs`), and a `Check` compares the pairs it keeps one at a time
(`compare`), from any thread through `step` until `stop`. A shared solid
(`Shape::common`) thicker than `CONTACT_TOLERANCE` (twice its volume over
its area) interferes, a thinner one or a distance within it is contact, and
any other pair is clear with the ends of its smallest gap. The gap comes from
`Shape::closest`. The kernel's own distance misses closer spots of freeform
faces, so it follows the pairs of their triangles from the one that can hold
the closest spot on, until none left can beat the best spot found. A cap
ends that search too, and `Gap::least` then says how close the parts can
still lie. A pair with a freeform
face is measured first and intersected only when it meets, since that
boolean takes seconds. Another instance of the program compares the pairs
without shared memory (`src/interference/remote.rs`): `Check::request`
writes them as bytes, `serve` compares them there and `Check::land` takes
each reply, or notes that the pair broke down there. `Kept` holds each pair's result with `Weak` references to the two
source `BuiltModel`s and the placements it was found for, so a new `Check`
reuses a pair whose sources are the same allocations and whose placements
are equal. While the panel is open it also holds the shapes, which know a
body again in a new build that left it alone (`Kept::release` drops them).
Each check puts its pairs ahead of the older ones, drops pairs whose sources
are gone and keeps at most 1000, or all of its own. A pair that broke down is
not kept. Specs: `docs/specs/assembly.md`,
`assembly-parameters.md`, `document-kinds.md`, `joint-snaps.md`,
`interference.md`.

### 3.5 Model cache (`crates/model-cache`)

`ModelCache::parts_list` (`src/parts_list.rs`) asks for the accepted assembly
through `soon` with `Build::Built`. It bounds the walk of the occurrences before
allocating rows. It checks each assembly's build errors, looking up the exact
source model in the cache for a rigid placement and using the assembly held
with a flexible one. Before copying any overrides it checks the borrowed
expressions and parameter scope. Each source and set of effective overrides
gets one quantity. The containing assembly and original instance identify
the row for every pattern copy and repeated visit during this count.
An error anywhere withholds the whole list.

`ModelCache` (`src/lib.rs`) is one per open project, shared by its tabs,
instances, thumbnails and export. It builds each data through the `Kind`
registered for its module (`src/kind.rs`): `PartKind` (`src/part.rs`),
`AssemblyKind` (`src/assembly.rs`) and `DrawingKind` (`src/drawing.rs`), listed once in `modules::kinds`
(`crates/modules/src/lib.rs`) and passed to every constructor
(`ModelCache::new`, `in_background`, `remote`, `Replica::new`). A kind
builds through `KindBuild` (the view, the session or not, the inputs and
`prepare`), says when the session changes what it shows, records what a
build reads (a part's build reads `persistent_part(WALKED)`, the steps but
their names, parameters and units, and only one whose messages name a step or
body also `persistent_part(NAMES)`, so any other build holds through a rename
and a material change), gives the model that stands in for a first build, and
writes and reads its build for the web worker. A `Shown` is the model plus what
the kind built beside it, `BuiltAssembly` for an assembly, read with
`Shown::output`. Three builds per data: `Built` (to the
end, ignoring the session), `Shown` (as the session shows it) and
`BeforeDraft` (the steps before an open draft, for edge picks), plus
`Overridden` for a part placed with parameter overrides or an assembly
placed with positions of its own, keyed by an id of the values that change
it, so instances with equal values share one build. Two more serve a part
edited in its assembly
(`ModelCache::hosting_tracked`): `Drafted` builds a part with its open
draft spliced in and every step to the end
(`PersistentData::build_drafted`), and `Hosting { way, edited }` builds
the assembly as its session shows it without the instance `way` leads to,
through any number of placed assemblies (`Way`, `src/way.rs`), placing
`edited` without overrides as `Drafted` and with overrides as
`DraftedOverridden` (`Inputs::showing`). A placed assembly that reaches
`edited` builds as `Around { edited, joints }` while the draft is open: to
its end, without its own session, placing `edited` the same way, and with
the joint positions its instance sets. Nothing else set on an instance
reaches through the assembly it places. `Hosting` leaves the edited
instance out like one hidden inside a placed assembly, so an assembly
placed twice builds once. No `Built` or `Overridden` build ever places an
open draft (`Build::drafted`), so those are safe to share. The draft is
spliced in under each placement's overrides. `InPlace { host, instance, before_draft }` builds
the edited placement itself with the overrides of `instance`, read from
`host` (`ModelCache::placed_tracked`, `before_draft_placed_tracked`), up to
the open draft as `Shown` does or before it as `BeforeDraft` does. A
placement whose overrides change nothing shares the plain `Shown` and
`BeforeDraft` builds. `Others(id)` builds a part up to the draft somebody
else in a live session has open, beside its own walk and without the build
notice or Stop (`ModelCache::others_tracked`), or the parts such a draft
moves in an assembly (`Assembly::build_others`). It gives way to the user's
own builds: a replica gets one only while no other request waits and loses
one that runs for a second when an own request comes
(`ModelCache::make_way`), a walk on a thread ends at its next step once the
draft is gone or has changed for a second, and only its newest state is kept. `ModelCache::hosted_placement` reads where the last
`Hosting` build placed the edited instance, starting no build.
`ModelCache::hosted_runs` lists the builds of the edited part to its end
with the draft that the last `Hosting` build placed at any depth, one per set of
overrides (`override_id`), starting no build, and `drafted_ready` the
part's own values built with the draft, starting that build in the
background when it is not cached. The `Hosting` build starts the latter
beside its sources too, so it usually lands with the host. The Part
workspace reads them for the dialog's status lines about the other
placements and its `dump`.
Export, thumbnails and the assembly's own tabs never ask for any of them. A
`Hosting` build reads the edited part's session, so opening, changing,
closing or accepting its draft builds the host again, and
`ModelCache::release_hosting` drops a host's builds, the `InPlace` builds
of that instance, and the drafted builds nothing else places once editing
in place ends or its tab closes. An
overridden build walks without the part's walk cache. Each entry
keeps its view, its validator, the entries of the sources it placed, and
its reads. An inline part's walk reads the parameters of its host
assembly through `ProjectInputs::outer_parameters`, and its entry keeps
the names and values it read (`OuterRead`, `src/inputs.rs`), so changing
an assembly parameter rebuilds only the inline parts that read it. Besides the build of each data used last, the eight older
builds used most recently across the whole cache stay, so undo finds them
(`OLDER`, `drop_oldest`). Each entry notes when the project used it last
and when a read only copy of the project (`ProjectView::is_read_only_copy`)
did, so what copies use changes neither which builds stay for the project
nor which one stands in for its next (`last_used`), and browsing History
never leaves an earlier model in the present. The builds only copies used
stay besides those, so a point of History visited before shows at once,
within a bound the caches of all projects share (`Copies`,
`src/copies.rs`, section 3.13). The worker keeps none for copies, since the
page does. `release_copies` drops them when the last tab of the project
leaves History, frees them on another thread natively
(`Background::discard`) and lets go of the builds running for a copy, whose
results nothing keeps. `retain` drops nothing for a copy, which may lack
data the project holds, nor what a copy used. The shown model a view got stays the answer
for that view while the kept and running builds stay as they were
(`answers`, `generation`), so the places of one frame that ask for it,
each row of the Parts panel among them, check the kept builds once. The
generation moves when a build is kept (`entry`), when an older entry
becomes the one used last (`cached`), when a background or remote build
lands, fails, crashes, is stopped or its shown build is dropped, and
when a replica that never runs is given up (`notify_landed`), when `retain` drops entries and on `release_hosting`.
`retain` also lets go of the answers of data its view no longer holds. Every build claims its data and view while it
runs (`src/building.rs`), a placed source inside another build too, so a
second build of the same data, a thumbnail's or another tab's, waits for
the first and takes its entry. A build inside another waits only for a
thread that does not wait for it in turn, which a loop of placements would
cause. Each waiting build is recorded with the build it waits for
(`waiting`), which that check follows only while the build waited for
still runs. Natively an assembly's build first starts the builds of the
sources no entry holds on scoped threads, at most one per core across the
cache (`with_sources_started`), so placing them waits for builds running
at once instead of making them in turn. The build that started them waits
for those threads before it ends, so none of them may wait for it: this
holds because `insertable` refuses every placement that loops. Their
claims record the build that started them (`Building::started_by`), so
letting go of a build lets go of the threads started for it, but one
another build waits for keeps building for that one (`Building::let_go`).
The step a background build's notice names, and Stop leaves out, is the
one walked longest by the builds a stop would end, else by the builds it
waits for (`Building::running_for`), and Stop also lets go of the build
walking that step. The threads of a stopped build, kept in `stopped` until
their claims drop, build no further source and start no threads, while a
build whose caller takes its result, a thumbnail's, builds on and keeps
nothing. Natively a walk also tests the solids a boolean reaches for
overlap on up to one scoped thread per core (`available_parallelism`,
`crates/modeling-module/src/walk/overlaps.rs`), each on copies made before
the threads start, and ends them before the step goes on, so builds
running at once can each hold that many beyond the one build per core.
Every model a build makes is triangulated at the view's deflection
before the cache hands it to anyone (`build_data`,
`model_mesh::rich_mesh::triangulate`), whether it builds where asked, on a
`Background` or in a `Replica`. On the web a cache whose worker never
started, or was given up, builds and triangulates on the page this way.
`src/background.rs` runs builds through a `Background` (native
threads), `src/remote.rs` through a `Remote` (the web worker), whose requests
list the models the page holds, so the reply sends only the others. Both let the
last model stand in and support Stop (`Halt::Stopped`, `Halt::Crashed`).
`src/notes.rs` tells the app the step each build is on (`Notes`), which a
crash of the process leaves noted, and leaves out the steps an earlier run
of the app closed on (`Halt::Closed`) until `ModelCache::build_again`. That
changes a model without a change of the project, so the views of every open
project ask again each frame while a step is left out this way
(`track_left_out`). A model without one of its steps makes no thumbnail
(`ModelCache::is_partial`).
A stopped build of a read only copy fails instead of leaving a step out,
which would leave it out of the project's builds too. It fails for every
copy that asked while it ran (`Running::ask`), as a merge review and the tab
showing it ask with a copy each, and not for a copy made later.
Natively a panicking build is caught (`catch_unwind` in `background.rs`)
and remembered as a failure that never reruns while its inputs hold. On
wasm a panic aborts the instance: the worker's death is caught by
`worker.rs` (`died`) and counted toward `Halt::Crashed`, a panic on the page
ends the app. Whether the downloaded wasm toolchain settings change the
panic strategy is unverified. Stop natively cannot end the thread: it
leaves it running in the kernel until its call returns, drops the part's
walk cache that thread holds so later builds start a fresh one
(`ModelCache::stop`), halts the step and builds again without it.
`NoBuildsHere` asserts in debug builds that a thread neither builds nor
waits, and the shell enters it in `App::view` and, on the web, in
`App::update`. Specs: `docs/specs/background-rebuild.md`,
`pending-nodes.md`.

### 3.6 Compute graph (`crates/computegraph`)

A typed DAG (`ComputeGraph`, `src/lib.rs`) of nodes written
with `#[node]` (`crates/computegraph_macros`). `ComputationCache` keeps
outputs and reruns a node only when its inputs changed (outputs must be
`PartialEq` to be cached). A node may return a background output
(`src/background.rs`): the work runs through the context's `Spawn` while
dependents read the node's last output. Without a spawner (the web) it
runs where the graph computes. `Spawn` stays apart from
`model_cache::Background`: the graph wakes its host once per piece of work,
a build may land several models and readies each one. The scene graph of
the viewport is the main user. A node type may be generic. A node marked
with `?` returns a `Result`: its error fails every compute that needs the
node (`ComputeError::NodeFailed`), and the cache keeps the failure like an
output, until the node or an input changes.

### 3.7 Viewport (`crates/viewport`) and the modeling view (`crates/modeling-workspace`)

**`viewport`** turns plugins into a frame. A plugin is itself a compute
graph node that returns a `SceneGraph` with update and render ports
(`src/pipeline.rs`, `ViewportPipeline`, `SceneGraphBuilder`). A plugin
behind another one changes the nodes and ports of its scene graph with
`SceneGraph::edit`, which checks the type of the plugin state. `Viewport`
(`src/lib.rs`) holds the pipeline, the current `ProjectView` and the plugin
state behind a mutex (`ViewportState`), which the app reads and writes with
`plugin_state` and `with_plugin_state_mut`. Erased primitives wrap render
output because iced's `shader::Primitive` is not object safe. Only the
last chain of the pipeline's plugins draws and takes events. A second
pipeline set with `ViewportPipeline::set_host` is a host chain: each frame,
before the front chain, the viewport computes only the port the host's
scene graph names with `SceneGraph::with_backdrop`, with the host's own
caches and against the same `ProjectView`, and hands its value as a
`viewport::Backdrop` (`src/backdrop.rs`) to every `Backdrop` input of the
front chain no edge feeds (`ComputationContext::set_fallback_cached`).
Events see the backdrop of the last frame. The host takes no events, has
no state of its own, and counts in `pending`. The two chains share the
front chain's camera, so the host's output must already be in the front
chain's coordinates. The program
`unwrap`s the pipeline result on every event and frame
(`ViewportProgram::update`, `ShaderPrimitive::primitive`), so a node of a
scene graph that can fail needs a way to show that first. It also needs
`ViewportPipeline::update` to give the plugin state back on an error, which
it takes and loses today. No node of a scene graph can fail yet.

**`modeling-workspace`** is the one viewport plugin, used by both Part and
Assembly tabs (`src/viewport.rs`, `ModelingViewportPlugin`). Its scene graph
nodes are in `src/viewport/scene_nodes.rs`: `ModelNode`, `MeshingNode`,
`BeforeDraftNode` and its meshing, `SceneBoundsNode`, `SceneGeometryNode`,
`SceneMaterialsNode`, `RenderNode`, `UpdateStateNode`, `AroundClickNode`, `InitStateNode`, plus sketch overlay and definition
nodes (`sketch_overlay.rs`), the drafts of others as one more translucent
volume of the overlay layer (`others_drafts.rs`), the nodes that find sketch regions
(`sketch_regions.rs`) and reference images.

- **Sketch regions.** `RegionSourcesNode` lists the sketches whose regions
  show, only the edited one while a sketch is edited, each reduced to its
  points, curves and construction marks. A change that moves no curve
  therefore starts no work. `SketchRegionsNode` finds them as a
  `Background` output and keeps what it found per project next to the model
  cache (`RegionCache`), so another tab, a sketch shown again and a region
  an edit left alone reuse their fills, and `shown_profile_after` searches
  the point inside a region again only where a loop of it changed. Until a
  run lands the fills follow the curves they were found from, and one that
  can't is left out (`RegionMesh::along`). A sketch whose curves cross at more than
  `REGION_CROSSING_LIMIT` points (`too_busy_for_regions` in
  `crates/modeling-module/src/profile.rs`) gets none. The suggestion bar
  reads from the outbox whether the edited sketch closes a region.
- **State.** `ModelingViewportState` (`src/viewport/state.rs`) has four
  parts of public fields. `view` (`ViewState`) is the camera, the drawn
  model, the selection, the hover and the pointer. `tools` (`Tools`) is
  what the active tool, its handles and its previews need. `inbox`
  (`Inbox`) is what the app tells the view (header and column heights,
  touch density, pick mode, section planes, the parts the Export dialog
  holds, `part_picks.rs`). `outbox` (`Outbox`,
  `src/viewport/outbox.rs`) holds the `ViewRequest`s the app takes in
  `refresh` (sketch changes, a finished tool, a picked plane, a
  manipulator move or a two-finger undo) and what the last builds
  reported: the step errors, warnings and notes of the newest model, and
  the step faces, parts and sketch conflicts of the drawn one. The app
  reads and writes the parts from many files of
  `crates/cadara/src`.
- **Sharing.** `view`, `tools` and `inbox`, and the selection, the sketch
  profiles, the walked sketches and the step faces inside them, sit behind
  `Shared` (`src/viewport/shared.rs`), a reference count that copies on
  the first write while shared. The update node writes `view`, `tools`
  and `inbox` on every event, so each event copies these three parts once,
  without the collections behind their own `Shared` (about 1 KB on the
  plate of `tests/view_events.rs`). The render primitive and every
  `plugin_state` reader share the parts. The state's equality is still by
  value, so it publishes a change exactly when a field changed.
  `tests/view_events.rs` pins both: the bytes a hover, a frame, a read and
  the render node allocate do not grow with the selection, and events keep
  the profiles of a shown sketch. `ViewState` also holds the pointer and
  gesture state and so changes on every pointer move: a renderer gathers
  what it draws into its own values rather than keying on these parts.
- **Gestures and navigation.** `Recognizer`
  (`crates/viewport/src/gesture.rs`) turns mouse, touch and touchpad input
  into gestures, `navigation.rs` and `camera.rs`
  orbit, pan, zoom and frame. Semantics: `docs/specs/ux-core.md`
  section 1.
- **Picking.** CPU ray picking over the `RichMesh`
  (`crates/model-mesh/src/rich_mesh.rs`, `picking.rs`): faces by ray
  against the triangles (`face_hit`), edges by screen distance to their
  polylines. No GPU readback, so native and web behave alike. A pick asks
  `RichMesh::pick_index` (`crates/model-mesh/src/pick_index.rs`), boxes
  within boxes around the mesh's triangles and edge segments, for those
  along the cursor's ray or near it on screen, so its cost follows what
  lies under the cursor and not the size of the model. The boxes do not
  depend on the camera, the viewport size or the Section. Those of a model
  are kept with its `SourceMesh` in the model's own frame, so natively every
  instance shares them and dragging one makes only the boxes around the
  instances anew. A Part and a mesh read from a worker's bytes, as on the
  web, have no source mesh at hand and box their own triangles, there once
  per instance. Natively `MeshingNode` makes the index with the mesh, in the
  background once the tab shows a first mesh. On the web, which has no
  thread to spare, the first pick makes it, so the poses of a drag box
  nothing. `RichMesh::bounds` and `RichMesh::step_faces` need no index. The
  boxes take 50 to 70 bytes per triangle and edge segment. iced
  hands the view every pointer move queued since its last turn, each with
  the pointer's last position, so `UpdateStateNode` hovers only the move
  that is at that position. A press, a drag and a sketch still see every
  move. `model_picks.rs`, `sketch_picks.rs`, `plane_pick.rs`,
  `axis_pick.rs`, `pick_list.rs` and `box_select.rs` build on it.
- **Sketch interaction.** `sketch_mode.rs`, `sketch_input.rs`,
  `inference.rs`, `point_drag.rs`, `curve_drag.rs`, `constrain.rs`,
  `dimension_layout.rs`, `ruler.rs`. Drags solve in `modeling-module`
  (`sketch_solve::DragSolver`). The update node, the overlay and the value
  pills of the Part workspace all place the dimension values through
  `dimension_layout::shown`, which lays them out once (section 3.13).
  `dimension_layout::layout` leaves values the user placed where they are
  and gives each other one the first of its spots clear of the panels, the
  other values and the sketch's curves whose dimension line crosses no curve,
  else the least covered one. A `SpotGrid` (`spot_grid.rs`) files the curves
  and the values placed so far under the cells they touch, so a spot is
  checked only against what lies near it and along its dimension line.
- **Scene.** `SceneGeometryNode` gathers the shown mesh into a
  `scene::Geometry` once per mesh (`Geometry::of`,
  `crates/scene/src/geometry.rs`): one occurrence per shown part, also
  one inside a placed assembly (`BuiltModel::leaves`), with its path,
  transform and first body, the occurrences of one part sharing a source
  mesh however deep they sit, and the `RichMesh` itself as the world
  mesh. A source mesh is the kernel's mesh of the placed part
  (`model_mesh::rich_mesh::SourceMesh`), which each `MeshPart` of an
  assembly carries. A Part's source mesh is its world mesh. `SceneMaterialsNode`
  resolves the material of each body of the shown mesh in the project as
  it is now, so an edited color shows while a build still runs.
  `RenderNode` adds the clip planes (`state.clip`, through
  `scene::clip`) and the camera as a `scene::View` (`Camera::view`) into
  the `scene::Scene` of the frame. The crate docs
  (`crates/scene/src/lib.rs`) are the contract: units, what identifies
  an occurrence, what the revision promises and the depth convention of
  the overlays (`scene::depth`).
- **Host backdrop.** With `DrawMode::Dimmed` the plugin is a host chain:
  its scene graph names its `scene::Geometry` as the backdrop. With an
  `Embedding.hosting` set, `ModelNode` asks the cache for the `Hosting`
  build. A front plugin turns the `Backdrop` it is handed into a
  `scene::Backdrop` moved by the inverse of `Embedding.placement`
  (`HostBackdropNode`), so the edited part keeps its own coordinates for
  the camera, picks, manipulators, overlays and sketches, and
  `RenderNode` puts it into `Scene::backdrop`. `RenderNode` sets
  `Scene::light` to the placement's turn, so the rasterizer's faces and
  the tracer's studio light and floor are lit from the assembly's frame,
  as the part was lit in the Assembly. The tracer lays its floor under
  the backdrop's positions too (`tracer::geometry::ground`), so the floor
  and its shadows lie where the Assembly has them.
  A click that hits nothing of the part leaves `UpdateStateNode` as
  `ViewRequest::Missed`, and `AroundClickNode` after it, the only node that
  tries a click on the backdrop, names the instance hit, for the shell's
  notice.
- **Rendering.** `RenderPipeline` (`rendering.rs`) draws a frame in two
  stages sharing one render pass and its depth texture, after a pass of its
  own for what lies around a part edited in place. The surface stage
  (`Surface`, `rendering/surface.rs`) draws the frame's `Scene` and writes
  the depth of the visible surface by the convention of `scene::depth`.
  Modeling uses the rasterizer (`rendering/rasterizer.rs`). `MeshBuffers`
  (`rendering/rasterizer/mesh_buffers.rs`) uploads the run of the
  world mesh of each instance of the shown document once
  (`Geometry::instances`), so the parts inside a placed assembly add no
  draw calls, with the body and the shading normal of each
  vertex, the normal packed into 32 bits (`rendering/normals.rs`). A
  `Scene::backdrop` is drawn by `Surroundings`
  (`rasterizer/surroundings.rs`), made with the first backdrop, from buffers
  of its own with positions, normals and edges moved on the CPU. A pass
  before the main one draws the studio of the traced view (`Layer::Ground`),
  the backdrop's faces (`fs_backdrop`, only their outside while no section
  opens the bodies) and its edges as lines one pixel wide, from afar with
  their curves simplified to within about half a pixel. The main pass clears
  the depth and draws the part over all of it (`Layer::Model`), rasterized or
  traced. It then pauses for one more pass, in which `HiddenLines`
  (`surroundings/hidden_lines.rs`) notes for each pixel the number of one of
  the backdrop's edge lines that the part does not hide there. It reads the
  part's depth as a texture and compares each line with the depth the part's
  face has where the line runs, not at the middle of the pixel, so no shift
  toward the eye is needed. The main pass goes on and draws the lines again,
  very faint, each only in the pixels with its number, so lines over each
  other add up to no more than one. The overlay layer calls for that
  (`faint_lines`), so the lines lie below the part's edges, or above a shown
  reference image. So the part always shows, no
  blending needs sorting, and the depth the overlay layer tests holds the
  part and nothing of the backdrop.
  The backdrop gets no caps and no shadows.
  `FrontDepth` finds where a cut opens a solid in passes of its own, and
  `rasterizer/faces.wgsl` shades the faces by their interpolated shading
  normals and draws the caps. Ray traced (`rendering/tracer.rs`) draws
  the same face buffers, shading normals included, with the same cut
  calculation for first visibility. It keeps the world position, body,
  geometric and shading normals, cap color and exact depth. Secondary rays
  trace the source meshes. `tracer/rays.rs` uses Metal ray queries on
  supported Macs and the same lighting shader with a compute traversal
  elsewhere, including WebGPU. For the first bounce, the shader evaluates
  four lighting candidates and traces one with a weight that compensates
  for its chance of selection. A separate four-sample coverage mask smooths
  silhouettes outside section views. The final pass copies the depth at
  the pixel center. The studio backdrop and floor shadow write only color.
  The overlay layer (`OverlayLayer`, `overlay_layer.rs` and
  `overlay_layer/`) then draws everything over the surface from an
  `OverlayInput` (`viewport/overlays.rs`): the scene's `View`, `Clip` and
  materials and its own `OverlayContent` (the view state, the `RichMesh`,
  the sketch and the reference images), never a buffer of the surface
  stage. What a
  `View` leaves out (the orbit target that sets pixel sizes, the camera's
  right vector, the view cube's angles) it reads from the view state's
  camera the view is made from. It keeps its own copy of the `RichMesh`:
  the edges (`ModelEdges`, which finds the normals beside an edge only when
  a cut first draws it) and the triangles of the shown mesh (`ModelFaces`),
  which the face tints and the veil of sketch mode draw as index ranges.
  `Highlights::of` decides which faces and edges light up, and which faces
  take the paler tint, on a body whose material nearly has the usual one's
  color.
  The overlays have one sample per pixel and fade their own edges, since
  multisampling them would need the surface's depth multisampled too:
  strokes (`strokes.rs`, `stroke.wgsl`), lines one physical pixel wide such
  as the grid (`line_corner` and `line_coverage` in `overlay.wgsl`), and the
  handles and the view cube, whose shapes (`SoftShapes`, `soft_shapes.rs`)
  carry the distances to their edges. A new overlay with hard edges uses one
  of the three. The view cube draws last, sorted from back to front and
  without depth. `shader.wgsl` holds what
  both stages' shaders share. The rasterizer reads the look of each body
  from a small texture (`BodyLooks`, `rendering/rasterizer/looks.rs`),
  written when the materials change, and draws a body without a material in
  its blue gray. Meshes come from `occara::Shape::mesh_mapped_with_normals` at a
  fixed deflection of 0.01 (`modeling_module::VIEW_DEFLECTION`), made by
  `model-mesh` (section 3.13). Shading normals come from each face at its
  triangulation nodes. They rotate with a placement and follow the body
  indices in the mesh bytes of a part from the worker. Both renderers decode them with
  `rendering/normals.wgsl` and shade with the triangle's own normal where
  they vanish or face away from it. The renderer makes its own `Vertex`es from
  a mesh's positions (`MeshData`, `rendering::vertex_bytes`). On wasm
  `RenderPipeline` is `unsafe impl Send + Sync` with
  `TODO(wasm32): investigate why this is even required`
  (`rendering.rs`).

- **Progress.** The tab's `ViewState::appearance` holds the renderer,
  preview finish, studio and guide settings. These are session choices.
  The renderer writes progress shared by clones of that tab's appearance.
  A progress change leaves equality of the view state alone.
  `appearance::frames` delivers at most one outstanding request for
  another frame to the shell while a build or refinement needs it.
  `RenderPipeline` keeps drawing the modeling surface while the ray
  geometry is pending. A settled view keeps its shaded texture. A hover
  or a new selection draws over it without restarting the tracer.

### 3.8 The `Workspace` trait and the workspaces

Each workspace is a crate of its own (`crates/part-workspace`,
`crates/assembly-workspace`, `crates/drawing-workspace`), and what they
share, or the shell and a workspace share, is in `crates/workspace-kit`. No
workspace names another or the shell.

**The trait** (`crates/workspace/src/lib.rs`, `Workspace`) is what a tab's
workspace gives the shell: viewport plugins, toolbar groups, the history
group, panels, controls above the suggestion bar and the dialog
(`panels.rs`, `Panels`, a modal dialog
letting only Undo and Redo take presses and keys outside it, one that
`picks` also the view and the panels the workspace leaves open), `update`, `refresh`
after every message, shortcuts, subscription, undo, one level of the Esc
ladder, how its view reads the pointer (`pointer`, for the scroll settings
and native pinches), enter and leave, a word when the side panels went off screen
(`side_panels_hidden`), `close` for what an open dialog writes when its tab
or the window closes or editing in place ends (the Material dialog, whose
changes the recovery file does not hold), what the user typed and did not
save yet (`typed`, below), what ended with it when its tab
stays (`end`), the draft for the recovery file (`kept_draft`, `restore_draft`), and debug driver hooks. Each call gets a
`Context` or `ViewContext` (`context.rs`): the project, the view, the
registry, the tab's `Viewport`, the workspace's `Shared` state, the layout
of the floating panels, and a request list for the shell (`Request`:
open a tab, show a file error, render thumbnails, a notice, or a refusal,
which the next change by `commit` or `step_history` ends). With
`Context::read_only` (a tab in History) `commit` applies only session and
shared data and turns anything else, and `step_history`, into the notice
`READ_ONLY`, while `commit_user_state` writes into the copy the tab shows.
`Workspace::reads_only` names the messages that only read the data
(Measure, Section, Export, selecting, menus): `WorkspaceState::update`
(`crates/workspace-kit/src/kinds.rs`) refuses every other message with
the notice (`Context::refuses`), the
row menus grey their other entries (`ViewContext::guard_menu`), the
title menu greys them, the shell's toolbar and gallery leave the tools out
(`App::toolbar_groups`) and the shortcuts show the notice. A control a workspace draws in a panel of its own takes its
message from `ViewContext::writing`, and a test clicking every control the
window shows in History (`ShellHarness::active_refused`) fails for one that
forgot. It makes no double click and no drag. `Context::export_stamp` carries the shown point's date and
time into the name of an exported file, and
`Workspace::change_name` names one entry's changes as Undo does, for the
timeline, by the names things have in the views it gets. Spec: `docs/specs/document-kinds.md` section 4.

**Dispatch.** A workspace registers as the kind of its module through
`KindWorkspace` (`crates/workspace-kit/src/kinds.rs`: its module, label,
detail, icon, how a tab opens it, its `Shared` state, how its tabs show the
comments of everyone again and what a new document records to start in a
length unit, `start_in`), implemented in
the `src/boundary.rs` of each workspace. `Kind::of_workspace` turns
it into a `Kind` (`PART`, `ASSEMBLY`, `DRAWING` in
`crates/cadara/src/workspaces.rs`),
and `workspaces::kinds` is the one list of the app's, which
`workspaces::kind_of` reads. A kind makes its `Shared` state from that list
(`Kinds::shared`), so the Assembly's Insert picker and Parts panel read the
kinds of documents from `Shared::kinds` without naming the shell or the Part
workspace. `WorkspaceState` holds
a tab's `Kind` and its workspace as a `Box<dyn Dispatch>`, which calls the
`Workspace` trait with messages erased to `WorkspaceMessage` (made by
`WorkspaceMessage::of::<W>`) and the shared state lent as `dyn Any`, so a
message of another kind goes nowhere, logged in debug builds. `App` holds one shared state per
kind (`App::shared`, by module), so tabs of a kind share it. Drafts for
the recovery file of a data without an open tab go through
`Kinds::has_draft`, `kept_draft` and `restore_draft`. A copy's user
state goes through `Kinds::copy_user_state`, which writes the changes
`KindWorkspace::user_changes` plans from the original's (the modules'
`changes()`).

**Part workspace** (`crates/part-workspace`).
`PartWorkspace` is one struct implemented across most files of the crate.
The Parameters panel and the name completions it shares with the
Assembly workspace live in `crates/workspace-kit/src/parameters.rs`. What
the formulas take a parameter without a unit as is
`PersistentData::parameter_reads` in the modeling module, and the panel
keeps it with its rows until something they show changes.
`PersistentData::fitting` builds every formula reading a typed row to
choose the text to store and the line under the field. Both work on
`Formulas`, a table with all that reads it. For an Assembly
`workspace_kit::documents::formulas` adds the inline parts, and `HostReads`
keeps the result for one view of the project. An inline part has the units
of the Assembly around it (`PartWorkspace::units`), and both workspaces
rewrite the texts being typed when they find other units than on their last
update (`follow_units`). It owns dialogs, the Design tree, Parts and Parameters panels,
sketch tools, typing into numbers, pick fields, tool fit
(`tool_fit.rs`) and suggestions (`suggestions.rs`).
`selection.rs` (the largest file of the app) and its `selection/read.rs` fill dialog inputs from
viewport picks per operation kind, so every new operation touches them.
`selection/preselection.rs` seeds a new step from the selection, and
`selection/failed.rs` names the input a failure points at. The dialogs
write through `StepTool`, the Design tree and the panels through the tools
beside it (section 3.3), the Assembly's dialogs and panels through the tools
of `assembly-module` (section 3.4), and `crates/cadara/tests/tool_sessions.rs` records what
Extrude and Joint sessions write, so a change to either shows in the log. Part of the
workspace's state lives in the modeling session data (the draft, the
rollback, the active tool), part in `PartWorkspace` fields, part in the view
state, and caches sit in `RefCell`s so drawing can fill them.

**Assembly workspace** (`crates/assembly-workspace`). Insert, Move, Joint and Pattern
(`patterns.rs`) drafts, the Parts,
Joints and Parameters panels, the part drag (`drag.rs`) and joint handles.
While the Parts panel shows quantities (`parts_list.rs`), the tab keeps
the labels and counts with a weak reference to the project view and the
current language. The workspace refreshes them on a change. While waiting
or showing an error, it also checks the model cache's generation so a build
that lands or is retried on the same view can supply the counts. Drawing
the panel never walks the assembly. Before formatting, the tab counts each
setting once per variant that will show it and counts label bytes as it
fills the table.
`Layout::panels_shown` tells Esc and export whether the side panels show,
even when a merge review reserves a column for itself. The shell clears it
for an absent document whose previous view History retains. At export,
`parts_list/csv.rs` checks the view that drew the button and rechecks the
table if the build generation changed. It quotes the displayed text, guards
against spreadsheet formulas, bounds the file and hands the bytes and the
name with the shell's revision stamp to `workspace_kit::save` for the desktop
picker or the browser download.
The open Pattern dialog hands the view where its copies go
(`pattern_handles.rs`, `Inbox::part_pattern`), and the view makes the same
handles from it as for a sketch pattern (`viewport/pattern_handles.rs`).
Animate (`animation.rs`) subscribes to `iced::window::frames` while
it plays and commits each frame's joint values as `SessionChange::Animate`,
so the assembly rebuilds with the played joints in place of the stored ones
while the placed parts and their meshes come from the model cache and the
mesh cache. Stopping commits an empty list, which puts the parts back.

**Drawing workspace** (`crates/drawing-workspace`). Every edit of a drawing is
a call of `DrawingTool` (`crates/drawing-module/src/tool.rs`, section 3.2),
which returns its `Writes` or a `Refusal` with the words a tip shows. The
dialogs, the drags and the Drawing planner of `design-tools` all call it, and
`crates/drawing-workspace/tests/edits.rs` fails when the workspace builds a
change itself. The tool lives in `drawing-module`, since its rules read only the
drawing, and `design-tools`, `model-io` and `model-cache` depend on that module,
so a tool in one of them would leave the others without it or close a circle.
What needs a model comes in as numbers (`design_tools::layout::extent` for the
scale of a first sheet, a function for the size of each view on paper,
`model_io::dimension` for what a dimension measures), so the tool asks the
kernel nothing, builds for the web and takes the workspace's estimates as well
as the planner's exact projections.

The workspace owns the dialogs, painting and PDF export. It does not use the
modeling view. `SheetPlugin` (`sheet_view.rs`) draws paper, border and views
with a pipeline of its own (`sheet_view/paint.rs`, `sheet.wgsl`): one quad per
stroke, in millimeters of paper around the middle of its view, so panning,
zooming and dragging write only offsets. The shader leaves out the spaces of
hidden lines by the length a line ran before each stroke, so how many strokes
a view has doesn't grow with its scale. Strokes over the limit of one buffer go
into several (`viewport::buffer_pieces`, which the strokes over a model use
too). It takes the gestures of the modeling
view (`viewport::gesture::Recognizer`), which the shell reaches through
`Workspace::pointer`, and hands the workspace what they ask
as `SheetRequest`s in its state. After every message `refresh` lays out the
sheet on screen from the drawing, with the inputs of the open View dialog in
place of the saved ones, and puts it into that state.

What each view looks at and where it lies is worked out in `drawing-module`
(`layout.rs`): `Drawing::seen` follows a side view to its model and turns it, and
`Drawing::places` lays sides beside their views by the projection angle, so no
line depends on the angle. It keeps the middle of every view on the sheet
(`Rail::place`, which a drag on screen uses too), without writing a change, so
whatever lays out a sheet goes through it. `place::misfit` in the workspace says
which views the sheet has no room for. The open dialog (`dialog.rs`) is a list of changes:
the sheet on screen is the saved drawing with them applied, and Accept writes the
same ones.

What stands on a sheet is one list of lines and texts in millimeters of paper,
`model_io::page::Page`, which the screen, a PDF and a DXF file all draw, so they
agree. `model_io::sheet` makes it: `frame` the border and the title block, whose
places `Sheet::border` and `Sheet::title_block` of `drawing-module` give, and
`view` the lines of a view. `Pen` says how wide each line is. The writers are
`page/pdf.rs` (`pdf-writer`, with `subsetter` for the letters used) and
`page/dxf.rs` on `dxf.rs`. `font.rs` holds the one font, Fira Sans, which the app
shows too. No letter is kerned anywhere, so a text is as wide on screen
(`words.rs`, a canvas over the sheet) as in the files. `export.rs` refuses a view
without lines and hands the finished file to `workspace_kit::save`.

A dimension names the edges and faces it measures with a `TopoRef` of
`modeling-module`, the only thing `drawing-module` takes from it.
`model_io::dimension` finds them again in the built model
(`dimension/item.rs`), says how far the number can be trusted (`Trust`) and lays
out lines, arrows and number for any place of the number, so a drag measures
nothing. `Dimensions` (`measured.rs`) keeps what each dimension read from the
model whose lines are on the sheet, and the old number while new lines are
worked out. `Item` and `Source` of `view-lines` say which edge or face a line on
the sheet is of, which is how a click finds what to measure. In a section
`dimension/cut.rs` turns the clicked line into the side of a round face or the
ends of one piece of a flat one (`ItemRef::cut`), and tells what the cut took
away. Between two parts it saves the side as each part and as the Assembly has
it (`CutSide`), so a part that was turned gives `Trust::PartTurned`. The dialog
and the command both ask it.

`Drawing::apply` replays entries of other people, so it checks the numbers and
the letter of a section and the numbers of a parts list itself. `DrawingTool`
refuses the same earlier, with a reason.

A parts list takes three steps, none of which stores what it counts. `ModelCache::parts_list`
counts the placements the build of an Assembly made, the same count its Parts list shows, and
`count_parts` does so for a model at hand. `design_tools::layout::parts` turns that into rows with the
numbers `PartsTable::numbers_of` (`drawing-module`) gives, and says which number each solid in the
lines of a view has. `model-io` lays them out, `parts_table.rs` as lines and texts within the
border and `balloons.rs` as circles around the view that keep clear of what is there and whose
arrows don't cross. `Lists` (`lists.rs`) keeps each step in the workspace until what it is
made of changes. `Table::free_place` says where a new list covers no view. An export of the
sheet writes the numbers it shows and no change saved yet, so a printed number stays with its
part. `design-tools` runs the same functions for a command, a PDF of an assistant
and the free place of a new view.

`Lines` (`lines.rs`) asks `ModelCache::view_lines` (section 3.14) for the lines
of what a view shows, kept by its `Subject` (`design-tools`, `layout/lines.rs`: the data,
exploded view, parts left out, how it is turned and where a section cuts), and again
only once the cache holds another model of it or the exploded view changed. So moving a view asks for nothing, two views
alike share their lines, and a view shows its last lines until new ones land.
Of the pictures it makes of them, one per scale and with hidden lines or
without, it keeps those on the sheet.
`failure.rs` then looks for a failed step or a part without a place in the
model, following an assembly into its parts, and `sizes.rs` keeps the exact box
of each model, since measuring it is slow.
A drawing holds no model: `model_cache::DrawingKind` builds an empty one. Its
thumbnail comes from `KindWorkspace::thumbnail` instead (`thumbnail.rs`), which
waits for the lines through a `Lines` of its own, lays the first sheet out with
the same `Lines::lay_out` as the tab (`layout.rs`) and draws the same strokes on
the CPU (`sheet_view/paint/raster.rs`, which follows `sheet.wgsl`, and a test
compares the two). The project may delete what the drawing shows meanwhile, so a
thumbnail waits through `model_cache::Awaited`, which gives up on a model the
cache dropped again, and keeps the models it got. The inputs of the View dialog live in
the workspace with their own undo, not in session data, so the recovery file
keeps none.

**Section, Measure and Interference** (`crates/workspace-kit/src/analysis.rs`,
`crates/workspace-kit/src/analysis/`) are shared by the Part and the Assembly workspace.
Measure's quantities come from
`crates/model-io/src/measure.rs`: a `Question` about the picks or about a
body measured alone, which a `Job` (`analysis/measure/job.rs`) has answered
on a `background::spawner` thread that wakes the app, on the web for a large
one by a Web Worker of its own that gets it as bytes (`measure::remote`)
and ends once it answered. The bytes leave the triangles out, so the page
reads the box of a pick measured to a plane and sends how far the plane has
to reach.
Dropping the `Job`, with other picks, the panel or the tab, stops the
kernel's distance through an `occara::shape::Stop` or ends the worker. The
answer about a body is kept while its shape stays the same.
`analysis/interference.rs` starts a
`Check` on the occurrences of the model the view shows whenever that model
changes and no drag or open draft holds it, on a `background::spawner` thread
that wakes the app after each pair and holds the `Check` only through a
`Weak`, so dropping the tool with its panel, tab or document ends the
thread after its pair. On the web a `Runner` (`interference/away.rs`) hands
the pairs to the hook `AWAY`, which the app sets to `worker::check`
(section 3.12), and starts another worker with the pairs left when one
breaks down. Each check adds its results to `Analysis`'s `Kept`. The panel's
rows are found once per result (`interference/rows.rs`), not per redraw. As
pairs land it meshes their shared solids into a `GhostMesh` and sets
`Inbox::interference`, which the overlay layer draws as a ghost seen
through the parts (`overlay_layer/ghosts.rs`). The gaps draw over the view
as rings (`interference/marks.rs`, `icara::ring_marks`), and the pair of the
hovered or selected row goes to `Inbox::outlined_bodies` or the outlined
instances.

### 3.9 The shell (`crates/cadara/src/*.rs`)

- **App.** `App` (`src/lib.rs`) holds the active project in its own fields
  (`project`, `project_view`, `model_cache`, `autosave`) and the other
  open projects in `open_projects`. Switching tabs between projects swaps
  them with `std::mem::replace` (`src/tabs.rs`, `activate_project`).
  `update` runs `handle` then `refresh` after every message.
- **Tabs.** `Tab` (`src/tabs.rs`) is a project folder, a document, a data,
  its `WorkspaceState` and its `Viewport`. While the tab edits a part in
  place (`src/in_place.rs`) those are the part's, and `host` keeps the
  Assembly's document, data, workspace and viewport with its camera, the
  part's placement in it and the names of the instances down to the part for
  Back. There is one host, the Assembly on screen, also for a part inside an
  Assembly it places: `InPlace` (`crates/workspace/src/embedding.rs`) has the
  way down to it and the innermost Assembly, whose instance holds the
  overrides. `Tab::home` is what the tab
  stands for in the tab strip, its name, opening and closing documents:
  the Assembly's. `App::edit_in_place` answers `Request::EditInPlace`: it
  reads the placement and camera from the Assembly's view, builds the
  part's `WorkspaceState` and a viewport with
  `WorkspaceState::embedded_pipeline` (`crates/workspace-kit/src/kinds.rs`),
  and hands the camera over through `ModelingViewportState::adopt_view`.
  `App::sync_in_place` runs in every refresh before `close_vanished_tabs`:
  it ends editing in place where an instance on the way or the part is gone,
  with a notice the tab keeps until it is on screen, and when the `Hosting`
  build places the instance elsewhere it moves the camera by the change
  (`ModelingViewportState::move_view`) and rebuilds the pipeline. Back and
  closing the tab call `ModelCache::release_hosting`.
  A tab opened for one part of an assembly (`Request::OpenTab` with
  `select`) keeps it in `Tab::selects` until its view exists.
- **Branches.** `src/branch_switch.rs` creates, switches, renames, deletes
  and merges the branches of an open project, and
  `src/branch_dialog.rs` holds the questions History asks before. A switch takes every tab of the project out
  of History (`App::close_history`), so each goes on with its own viewport
  and camera, lets the tab on screen leave,
  flushes autosave so the drafts of the branch left are in the recovery
  file, and stops there when that write fails, since autosave writes only
  the open branch's drafts again. A write held back since another window
  saved first joins that log and leaves again, as the join may have deleted
  a branch (`follow_deleted_branches`, which lists a deleted branch again
  when this window has a draft on it). While `App::starting_branch` is set
  the project stays on a deleted branch until the new one started from it.
  It then opens the branch in the
  project
  and makes every tab of the project
  again from its view (`Tab::new`), so each tab shows the drafts and Undo
  kept on that branch. Each keeps the camera it had in `Tab::kept_view`,
  which `App::refresh` shows once the tab's view exists, after its
  workspace restored the camera saved on the branch. Tabs whose data the
  branch lacks wait in `App::closed_by_switch` until their branch opens
  again. `ensure_open` opens a project on the branch its user last had
  open (`Project::open_branch_of_user`).
  A tab that edits a part in place goes back to its Assembly (`Tab::home`).
- **What others write.** `src/arrivals.rs` keeps an `Arrivals` with a
  `project::Follower` for each open project that defers its arrivals.
  `ensure_open` turns that on for every project before it reads what waited
  beside the log, so no entry of a peer is replayed on the UI thread while a
  project opens, where a crash would come back at each start. Every
  refresh takes in the replay that landed (`App::take_arrivals`), after the
  workspace on screen caught up, so input made on the state shown is
  written on that state, and starts the next one on a thread of its own when
  something waits. One replay of a project runs at a time and two start at
  least 100 ms apart (`PACE`), so all that arrives in between shows as one
  update, and the view keeps what it shows until then. An edit of the user
  during a replay makes it start again with both, after a second of that on
  the UI thread, unless the last replay took a second or more. What no replay gets past is left out with a notice, and a
  replay that fails as a whole is tried again only when something new
  arrived. The entries come from the sessions (section 3.1) and from what was
  saved beside a log, in tests and the `session` bench from the test itself.
- **Texts typed for something deleted.** What others write comes into an open
  project at three places, `show_arrivals` (`arrivals.rs`), `show_joined`
  (`project_io.rs`) and `with_assistant_project` (`assistants/authority/host.rs`).
  Right before, `App::typed_before` (`src/typed_text.rs`)
  asks the workspace of each tab of the project what was typed and not saved
  (`Workspace::typed`), each with a function that tells whether a project still
  holds its thing (`workspace::Typed`), and adds the shell's own name fields.
  Right after, `App::tell_lost_texts` puts the texts whose thing is gone into the
  notice. Nothing is remembered between messages, so what this window deletes
  itself never counts. The notice names a person only when the new entries that
  can have deleted the thing are all theirs. So a new name field, comment field
  or dialog only has to be in `typed` to lose nothing. Spec:
  `docs/specs/sessions.md` section 4.
- **Tabs not shown.** Only the tab on screen gets `update` and `refresh`
  (`App::with_workspace`, `crates/cadara/src/workspaces.rs`) and draws its
  viewport (`document_page.rs`). Every other tab keeps its workspace state and
  its `Viewport`: the view state, the last `ProjectView` it was given and its
  scene graph caches, which hold its last model and mesh. A tab of an Assembly
  lets those caches go once it was off screen for a minute
  (`App::let_hidden_scenes_go`, `ViewportState::drop_scene`), and the mesh
  cache then drops the placed meshes no view holds (`MeshCache::drop_placed`).
  The next frame of the tab places the kept source meshes again, or on the web
  reads the mesh the worker sent, with the camera and selection of the view
  state. On Linux the app then also gives the memory freed so far back to the
  system (`background::return_freed_memory`), which glibc otherwise keeps for
  its threads. The memory of a wasm instance never shrinks, so on the web the
  freed part only serves what is made next. A hidden Part keeps its scene: it
  takes 5 MB on the largest baseline part, whose mesh takes 75 ms to make
  again. A Part edited in place lets its scene go with that of its assembly,
  which its view draws around it. The GPU buffers are not per tab (section
  3.13). A tab catches up with the project when it shows again. Closing a tab
  drops its `Tab` (`App::close_tab`), but not its data's model cache entries
  or walk cache: those belong to the project and stay while the data does,
  until the project is released once no tab and no Projects page shows it
  (`release_unused_projects`, `project_io.rs`), which drops its model cache
  and, on the web, ends its worker. The window keeps the local session ids
  per branch in `App::released` so Undo and Redo resume only for the same
  folder, saved revision and user. An open draft also survives the closed tab
  in session data.
- **Closed tabs.** `App::close_tab` keeps the project folder, document, data
  and index of each closed tab in `TabStrip::closed`, for the session only.
  `App::reopen_closed` (`src/reopen.rs`) opens the last one that is still
  there. The list follows a renamed project like the tabs (`follow_tabs`)
  and data that moved into another document (`close_vanished_tabs`).
- **Pages and layout.** `home.rs` and `explorer.rs` are the Projects page,
  `page_undo.rs` its Undo with the notice that offers it,
  `document_page.rs` stacks the viewport under the header, panels and
  dialogs (a modal one above a blocker, with only Undo and Redo above
  it, without the blocker when it picks from the view), `layout.rs` has the size classes (`SizeClass`, Wide, Medium,
  Compact, Phone), the drawer and the sheet, and `view_frame.rs` decides
  where the free view lies and when to frame (`crates/workspace-kit/src/view_frame.rs`).
  `crates/workspace-kit/src/value_box.rs` places a value box beside the tip
  of its handle, for the Part and the Assembly workspace. Spec:
  `docs/specs/ux-core.md` section 5.
- **History.** `crates/cadara/src/history_mode.rs` puts a tab into History
  (`docs/specs/history.md`): `Tab::history` holds a `HistoryMode` with a
  copy of the project at the selected point (`Project::read_only_on`), a
  fresh `WorkspaceState` marked read only and a fresh `Viewport` drawing the
  copy, while the tab's own workspace and viewport wait in
  `HistoryMode::present` with their draft, selection and camera untouched,
  and swap back on `Back to present`, Esc, closing the tab or the window.
  `with_workspace` and `tab_workspace` lend the copy, so the workspace never
  sees the project, autosave and the recovery file never see the copy, and
  the copy is dropped with History. Stepping makes a new copy from the
  project and keeps the workspace and viewport. `Workspace::point_changed`
  then hides in the copy's empty session what the user state says is hidden.
  The model cache is shared, and a build of one point is taken for every
  other where what it read is alike, so only points not seen before build,
  from the walk cache. A drag along the timeline takes up a point at once
  when its model is kept (`ModelCache::shown_landed`), else only once the
  pointer rests there or lifts (`HistoryMode::passing`), so it never builds
  the points it passes. `poll_history` (after the
  workspace's refresh) takes the camera of the tab's own viewport over once
  the new one exists, keeps automatic framing off, notes the point on screen
  and adds the marks of changes made in other tabs. What the timeline
  lists (`Read`: the project's `History`, the points and marks of each
  branch, where the lines of merges start and the number of items left to
  review) is read by a `Reading`
  (`history_mode/reading.rs`) from a copy of the project, on a thread that
  wakes the window (section 4), and in the browser on the page in slices.
  The worker of the web build holds the view of the project and not its log,
  and handing it the log would serialize all of it on the page.
  `HistoryMode::read` is `None` until the first list is there, with the
  present as the only point. A `Reading` carries the mark of the log and the
  open branch it is of (`Of`), which the list keeps. Where the log grew
  meanwhile, the next one starts once it landed (`App::read_on`). It is only
  dropped, which stops it, where another branch opened, the log lost entries
  or the review of the items left settled some. The point on screen is
  the one whose copy shows the drawn model (`ModelCache::is_shown`), the
  selected one or one passed on the way.
  The selected one landed once the viewport drew its copy
  (`ViewportState::computed_version`) with its own model and not a
  stand-in, and did not build when nothing builds it any more and it has
  no model (`ModelCache::shown_landed`). `leave_tab` (`tabs.rs`) saves the camera of the waiting workspace
  too, and `HistoryMode::panels` keeps the side panels of a tab in History
  apart from the shell's `panels_shown`. The words of a mark come from the
  views right before and after its change (`Project::view_right_after`):
  `Workspace::change_name` names it and `Workspace::numbers_set` compares
  the two for the numbers it set. Only the marks the timeline names or is
  about to get theirs (`HistoryMode::wanted`: the selected one, those near
  it, the one under the pointer and those with room for a name), kept by the
  change's key and position (`HistoryMode::found`). `poll_history` stops for
  the frame after the change that takes it past 4 ms, and one change alone
  can take longer. The view after one change is kept as the one before the
  next (`LastView`). `history_mode/timeline.rs` draws
  the line on a canvas, `local_time.rs` of `workspace-kit` makes the local date
  labels, for comments too. The points of a branch come from `History::line`, which leads
  through the branches it came from, and a point keeps the branch it shows
  the project on, so its copy (`Project::read_only_on`) is what a branch
  from there starts as. With every branch shown (`Lines`) each has a `Row`
  of the points on it. `history_mode/branch_rows.rs` draws the row of
  buttons, the names beside the rows and the empty view of a point at
  which the document doesn't exist, where the page draws no panels of the
  workspace (`App::view_absent`). `Page::branches` carries the rows to the
  layout, which the timeline's height depends on.
  `history_mode/review.rs` holds the open review of a merge
  (`docs/specs/branches.md` section 6), which shows one of the three states
  of its `merge_review::Session` as the copy in the place of the selected
  point, while `Page::review` hides the timeline and `Page::review_height`
  tells the layout how much of the view its dialog covers.
  `history_mode/review/work.rs` runs what replays the project one step after
  the other, on a thread, and in the browser on the page with a frame drawn
  before each, `history_mode/review/dialog.rs` draws the dialog from what was
  listed last, with the choices pressed since filled in, and
  `history_mode/review/debug.rs` answers the debug driver.
  `history_mode/review/left.rs` holds the same dialog for the items left in
  the open branch, which has no session: each choice goes into the project
  at once (`Project::choose`), and the list is read again whenever the
  project changed.
  `history_mode/review/show.rs` switches the state and the document on
  screen. A review may show documents the tab isn't about: `Tab::home` says
  which one it came from. `history_mode/follow.rs` tells which copy the drawn model belongs
  to, for the timeline and the review alike. `Page::history` gives the timeline the suggestion bar's place in
  the layout, so framing counts it as covered.
- **Lessons.** `lessons.rs` holds the guided lessons, their steps and the
  one of the tab on screen, `lessons/card.rs` draws its card,
  `lessons/list.rs` the Learning Center on the Projects page,
  `lessons/parts.rs` makes the parts the hinge lesson places, and
  `lessons/text.rs` reads the texts. `App::sync_lesson` runs in every
  refresh while the offer or a lesson shows. It asks the workspace for
  `workspace::Facts` (`Workspace::facts`, for a Part in
  `crates/part-workspace/src/facts.rs`, for an Assembly in
  `crates/assembly-workspace/src/facts.rs`, empty by default) and compares each
  step's goal with them, so the shell knows no sketch, step or joint and nothing
  goes into the project. What lasts is `LessonsState` in the library
  state. The card's place goes into `workspace::Layout::card`, one more
  cover to `view_frame.rs`, which only value boxes keep clear of where the
  view isn't framed beside it. `lessons/around.rs` keeps the measured sizes of the
  prompts and notices the card makes room for. On a phone `Layout::opened_card` keeps the room of the
  opened lesson card free, and `document_page::drawer` takes that card in. `Show me` finds the control by the label the
  text names: `icara::point_out` wraps the document page, looks for the
  label among its widgets on each frame of a step, scrolls to it and draws
  the ring, so no tool knows of the lessons. A tool that left the toolbar's
  row is behind the `more` button of its group (`icara::more_id`), or on a
  phone behind the `More` of the tool strip (`icara::STRIP_MORE`), which
  gets the ring then. `icara::NO_CONTROL` marks a
  container whose text is only a name, `icara::USER_NAMES` one holding
  names the user gives, which are searched last, and `icara::CONTROL` a
  control as flat as its label. Spec:
  `docs/specs/lessons.md`.
- **Goals.** `goals.rs` finds the goals the tool search lists beside the
  tools and keeps the open one. The shell lists all guides in empty Search
  and opens the same list from the gallery, so a workspace need not
  request it. `goals/card.rs` draws its card in the
  lesson card's corner, and `assets/goals/en.json` holds every text, so a
  new goal is one entry there. The ring is `icara::point_out` again, which
  looks for a tool only in the containers marked `icara::TOOLS` (toolbar,
  gallery, suggestion bar). What comes before the first step is read from
  `workspace::Facts`. Nothing is saved. Spec: `docs/specs/goals.md`.
- **Autosave and storage.** The `storage` crate holds `files.rs`
  (`Autosave`, project logs, `.hinagata` archives), `fs.rs` and `fs/` (disk,
  browser IndexedDB, memory) and `layout.rs` (the projects root and the
  paths inside it). `project_io.rs` polls autosave for every open project
  and `ui/library.rs` of `workspace-kit` lists the Projects page and keeps
  `.library/state.json`, read field by field with an unreadable file kept
  (`open_state`) and changed through `change_state`, which hands what it held
  before and after to `storage::shared_json`. That writes only the difference
  onto what the file holds by then, so windows keep each other's changes, and
  a list whose entries merge one by one is named in `RECENTS`.
  `ui/install_user.rs` keeps the one user of the install in
  `.library/user.json`: `install_user` reads it or stores a new one, and
  `CurrentUser` tries again until that worked and is set on every project
  the shell opens (`write_as`), so its sessions record it and its views
  show its user state. While the user is not stored, the projects hold user
  state back from their logs (`Project::hold_user_state`, `private.rs` of
  `project`) and only the views show it.
- **File banner.** `project_io.rs` holds the one banner of file errors and
  notices (`ErrorOn` says where a message shows), `browser_storage.rs` tells
  of a browser that may delete the projects or lost them and exports all of
  them, and `page_message.rs` ends
  its messages: those of a page once another page shows, and brings back
  one that lasts after a later message took its place.
- **Listing.** `scan` in `ui/library.rs` lists every visible folder of the
  projects root (`visible_folders`). A card whose log and recovery file
  are unchanged since the last listing stays as it was, and an open project
  is listed from memory. Any other card reads the log's bytes and their
  BLAKE3 hash and takes the documents and folders from the folder's
  `card.cache` when that names the hash keyed with the root's
  `.library/card.key` (`Revision::keyed_hex`, so a card copied in from
  another root is stale), `CARD_LAYOUT`, the format and module
  versions of this build and the user of this install, whose open branch
  the card shows (`cached_card`). Only otherwise does it
  replay the log, counted by `replays()`, and write the cache again
  (`write_card_cache`), never for a project it can't open. The first
  listing, which after an update finds no current card at all, replays
  none (`Reads::Later`): its cards wait (`Known::Waiting`) with what
  an outdated `card.cache` of the same log says, and `card_reads.rs` reads
  them on a thread, on the web one per frame. Drawing takes what a card
  says with `Known::shown`, a decision with `Known::read`, which has nothing
  while the card waits, after `App::read_listed` read it. After each log
  write autosave reports the log it wrote (`Autosave::take_written`), and
  `project_io.rs` keeps the card of that project from memory
  (`keep_cards`), so a restart lists it with no replay, except while
  another window of the user switched to another branch than the project
  shows. The drafts of a card come from the recovery file at each listing,
  with the branch names the cache holds. A cache that names
  another log is stale by its hash, whichever window or tool wrote either,
  and the format and module versions keep a card of a newer build from
  hiding that this one can't open the project. `replays()` counts per
  thread, since a scan runs on the thread that calls it. In the browser a
  refused write of a card or the key is dropped like a thumbnail's
  (`failed` in `fs/browser.rs`). Spec:
  `docs/specs/projects.md`, "Listing without opening projects".
- **Stores.** Every file of the projects root goes through one
  `storage::fs::Store`, a trait over paths: read, the atomic write, the
  write of a file only while none is there (`create_file`), the
  guarded write of a log with its base `Revision` and backup (`take_changed`
  reports refusals, `found_missing` that the log was deleted meanwhile), the write of a file made from what it holds
  (`rewrite`), lists, folders, moves, deletes and the Trash, blobs for
  attachments (`write_blob`, `request_blob` and `take_blobs`, `read_blob`,
  and `storage::unused`, which removes those no saved file names), beside each
  large one what was read from it (`store_read`, a cache no save waits for,
  written with `write_cached`),
  and `poll_writes` and `busy` for writes that land later, with `unsettled`,
  `set_aside`, `aside` and `drop_aside` for a log whose window goes away
  before its write landed. Logs, the
  recovery file, thumbnails and `.library/state.json` are files to it.
  `hold` lets one window at a time have something, until it ends in any
  way. A browser has no such lock and lets everybody hold.
  `DiskStore` (`fs/disk.rs`) writes the file system, `BrowserStore`
  (`fs/browser.rs`) a mirror in memory that `load` fills from IndexedDB and
  writes back, and `MemoryStore` (`fs/memory.rs`) memory alone, for tests.
  In a Flatpak (`storage::sandbox`) `DiskStore` asks the desktop to move
  something to the Trash, which lies outside the sandbox.
  `run_cadara` installs `storage::fs::platform()` where the app starts, the
  one `cfg` that picks a store, and `storage::fs::store()` falls back to it
  in tests and tools that install none. A store is `Send + Sync`, since
  thumbnails are written from build threads. What an implementation must
  keep, so a later one (a server collection) can stand in:
  - `read` returns what is stored, or what a write of this process issued
    and has not landed yet. In the browser it misses what another tab did
    since, which `read_stored` finds.
  - `write_atomic` replaces a file whole: a crash, a failure or another
    reader sees the old bytes or the new ones, never a mix.
  - `write_guarded` replaces the file only while its bytes hash to `base`.
    Otherwise it leaves the file, returns `false` or reports later, and
    hands the stored bytes once to `take_changed`. Of two writers replacing
    the same content, at most one lands (a lock beside the log on disk, a
    marker record in the browser).
  - `rewrite` replaces a file with what a function makes of its content, and
    of two writers the second starts from what the first stored. A store
    whose writes land later may write first and find out then that another
    writer had stored something else: it runs the function again on that and
    stores the outcome. So the function gives the same for the same versions
    and never calls the store.
  - `report_replaced` compares the file with `base` without writing and
    hands a replaced one to `take_changed` like `write_guarded`. The browser
    reads storage for it, `busy` until then.
  - The copy at `backup` is stored before the new bytes or in the same
    transaction. When it can not be kept, nothing is written and the write
    returns `GuardedWriteError::Backup`. A retry with the same backup path
    finds the copy and keeps no second one.
  - A file written after a blob is stored after it, so no log names an
    attachment that is not there.
  - A write that lands later returns once issued, keeps `busy` true until
    it landed or failed, retries a failed write itself and reports the
    failure and the recovery through `poll_writes`. The shell remembers
    that failure separately from the result of a synchronous flush, since
    a browser flush can succeed before the transaction lands. Nothing in
    the app awaits a write. `busy` also stays true until `take_changed` gave what
    the write found.
  - A store that can lose its connection opens it again itself, and reports
    `WriteTrouble::Lost` once that fails or what it finds no longer holds
    what the window knows. `busy` stays true then, and nothing is written.
  - `may_be_deleted` says whether the browser may delete what is stored.
  - What `set_aside` keeps is there for other windows when it returns, at the
    place storage has the project at, and follows it once a move of that
    landed. `Autosave::leave` calls it while `unsettled` says
    that a write may not land, `join_aside` takes it in, and `Autosave`
    drops it once a log holding its edits landed. A store whose writes are
    over when they return keeps the defaults, which do nothing.
  - `folder_id` tells a folder from another one that took its name.
    Delete, Move, Export and `Copy to project` compare it with the folder
    the user picked right before they act (`App::project_folder`), and Undo
    after a visit to Home with the one it left.
  - `rename` and `remove_dir_all` of a folder act on what storage holds,
    also what another window wrote there that this one does not know. A
    guarded write to a folder another window moved or deleted leaves
    storage as it is, returns `false` or reports later, and
    `take_folders` tells once what became of the folder. `busy` stays true
    and `unsettled` says that the write did not land until then. A moved
    folder's log is handed to `take_changed` under its new path. The disk
    has no such report yet, so there the write fails.
  - A project is the one with its id, `project::format::project_id`, not the
    one at its path, since another may have the name by now. The browser's
    folder writes (`fs/browser/folders.rs`) check it in the transaction that
    moves, deletes or looks, and those of one place run in the order they
    were asked for, also after one failed.
  - `create_folder` makes a folder with its first file in one step or not at
    all, and never where one is: it takes the next free number and returns
    the path. In the browser the number may come later, through
    `take_folders`.
  - `find_aside` looks for the projects of what was set aside where they are
    not any more, and `take_folders` tells what it found.
  - `create_file` stores a file only while none is there, or one with the
    bytes the caller names as unusable, which it keeps first. Of several
    writers one stores and all get its bytes. A store whose writes land
    later answers `None` until it knows, and the caller asks again.
  - `create_dir` fails with `AlreadyExists` when the path exists, which two
    instances on one root use as a claim.
  - `take_changed` and `take_blobs` report to the caller that wrote: per
    thread on disk, per store in memory.
- **Order of a save.** `Save::run` (`crates/storage/src/save.rs`) writes the
  files of a project one after the other and ends at the first that fails.
  A crash, a kill or a power cut between any two of them loses nothing
  that was in a file before, by these rules:
  - Attachments first, then the log that names them.
  - A new piece of the log is read back before it joins the file
    (`GrowingLog::file`, `crates/project/src/growing.rs`). When it does not
    hold what went in, the whole log is compressed anew.
  - The log, then `draft.recovery`, `waiting.entries` and `viewer.state`: a
    dialog accepted into a change leaves the recovery file only once the
    log holds the change. In between both hold it.
  - `viewer.state` stays as it is while user state is held back
    (`Project::user_state_held`): it may hold the state of the user of this
    install, who is not known yet.
  - When another writer's log was found (`Autosave::held`), the files after
    the log stay as they are until the project joined that log and a save
    wrote it. The changes count as unsaved until then, and autosave looks
    at that log again like after a failed save. A browser learns of the
    other log only after it queued the recovery file, so there this rule
    does not hold.
  - One save of a project at a time. `Autosave` keeps what the files hold
    (`base`, `saved_len`, `kept`, a hash of the drafts, `saved_beside`) as
    the last landed save left it, so a save never starts from one that has
    not landed. It also has the drafts of every branch, since a save finds
    those of the open one in its view and writes the others beside them.
  - A failed save counts what it wrote and nothing else, and the next one
    writes the rest with everything newer.
  - `Autosave::flush` returns once every change is stored, or with
    `Autosave::held` set when another writer replaced the log.
    `App::flush_autosave` then joins that log and flushes again, and fails
    when the changes could be neither joined nor kept as a copy. So moving
    or renaming a project and an export read or leave complete files, and
    neither the window nor the last tab of a project closes over changes
    that are nowhere on disk. Only closing the window a second time, after
    it said that saving and the copy both failed, does. Dropping an
    `Autosave` and deleting a project (`App::wait_for_saves`) wait for the
    running save.
  - A write waits 200 ms for another window that saves the project and then
    fails, to be tried again. Closing the window tries again for 3 s
    (`Autosave::flush_within`), since it keeps a copy of the project when
    the save fails.
  - On disk the log, its backup and an attachment are durable before the
    write returns: the new file is synced, renamed, and the folder synced
    (`write_durable`, `fs/disk.rs`), which keeps the order over a power
    cut. A file system that can't sync a folder leaves the order to its
    journal. An offline copy gets the same with `Store::sync_dir`, for its
    folder and the one around it, before the project loses the work.

  `crates/storage/tests/save_on_thread.rs` kills a saving process at many
  moments, fails a write part way and lets two writers meet.
  `crates/cadara/tests/running_saves.rs` deletes a project while its save
  waits for the disk. A power cut is not tested. macOS ends the app at once
  on a logout or restart (`native_quit.rs`), which can now also cut a
  running save off. That leaves the old files or
  the new ones by the same rules.
- **Recovery.** `crates/storage/src/recovery.rs` reads and writes
  `draft.recovery`, which windows of one project share: `OpenDrafts` replaces
  the entries of this window and keeps the others, also those of a deleted
  branch this window only read. `ui/recovery.rs` of
  `workspace-kit` finds the open drafts through the workspaces, reopens them
  and guards a draft whose preview crashed the app (`draft.opening`). Autosave writes the drafts of the open branch
  and keeps those of the other branches as it last wrote them, reopening
  puts each branch's drafts into that branch's parked session data, and
  `PreviewGuards` key a guard by folder, branch and data, the branch being
  the one open in the folder (`PreviewGuards::open_branch`). Spec:
  `docs/specs/saved-format.md` sections 7 and 12.
- **Duplicate.** `duplicate.rs` copies a document from its row menu or
  title menu: the name, the materials of its bodies kept in the library
  (`materials::plan_keep_named`), `Project::duplicate_document`, the user
  state and thumbnails of the copy, revealing its row with a widget operation
  that scrolls the page. Spec: `docs/specs/duplicate.md`.
- **Documents Undo and Redo keep.** `undo_redo_project` asks `step_refusal`
  in `page_undo.rs` before the project's Undo or Redo takes a document away,
  and leaves one that was changed (`Project::edited_in`, for the Redo of a
  delete `edited_since_undone_in`) or has a draft of this device or of
  others (`others_have_draft_in`). `HomeState::returned_drafts` remembers
  the drafts that came back with an Undo, which a Redo may delete again.
  Spec: `docs/specs/projects.md`, Undo on the page.
- **Copy to project.** `copy_to_project.rs` asks for the other project,
  opens it with `ensure_open`, runs `modules::copy_document` on it, copies
  the user state and the thumbnails and shows its page. Spec:
  `docs/specs/copy-to-project.md`.
- **Beside the log.** `crates/storage/src/beside.rs` keeps
  `waiting.entries` and `viewer.state` in the project folder. Autosave
  writes them after the log and only once the log holds every entry of the
  project, `ensure_open` reads them before the drafts, and what waited joins
  the log once it is replayed. A file that no
  longer reads is dropped with a line in the log. Spec:
  `docs/specs/saved-format.md` section 14.16.
- **Notes of builds.** `crates/storage/src/building.rs` keeps the steps a
  window builds in a locked file of `.library/building` and finds those of
  windows that are gone. `builds.rs` joins what the model caches of the open
  projects build into it and hands what is left over to each new cache. Spec:
  `docs/specs/pending-nodes.md`, After the app closed during a build.
- **Import and export.** `project_io.rs` (projects and writing `.hinagata`
  archives), `project_import.rs` (reading an archive into a new project),
  `step_import.rs` (the file picker and the reads ahead of an import), and export (STEP, STL, 3MF, OBJ, DXF) in the
  `export.rs` of `workspace-kit`, `part-workspace` and `assembly-workspace`.
  The dialog the Part and the Assembly workspace open is `export/dialog.rs` of `workspace-kit`
  (`ExportDialog`), generic over how a workspace names its parts: a
  workspace lists them, hands it the parts clicked in the view and the Parts
  panel and builds the picked ones, the dialog keeps the choices and saves.
  Print is the same dialog with a `Print`
  (`export/print.rs`): it holds the bodies with the side each lies on, read
  from the triangles the view made (`Printable`, `crates/model-io/src/print.rs`,
  which also picks sides and arranges the plate, looking for the points
  furthest along a direction in boxes, `reach.rs`, since a round body from an
  STL file has thousands of flat faces), lays the ones as one that
  no straight pull takes apart (`crates/model-io/src/interlock.rs`), draws them in software on a
  canvas whose pixels know their face (`export/picture.rs`) and hands the
  file to a program (`export/slicer.rs`). `export/files.rs` names the files of an export per part
  and writes them into a folder, or into one zip on the web, each before the
  next is made, so only one lies in memory. `export/size.rs`
  refuses one with too many triangles before any is made. The STL, 3MF and
  OBJ writers are in
  `crates/model-io/src/mesh_export.rs`. `export/objects.rs` groups the bodies
  of a part into the objects of a 3MF, by the boxes
  `crates/model-io/src/together.rs` finds overlapping. The STL reader is
  in `crates/modeling-module/src/operation/import/stl.rs`, where the walk of a
  Part reads it too, and the documents a STEP or STL file
  imports as are in `crates/model-io/src/step_import.rs` (`add_document` for one
  Part, `add_assembly` for an Assembly, which `step_dialog.rs` asks about like
  about the unit of an STL file,
  `add_step` and `add_instance` for a file imported into an open document,
  which its workspace asks for with `Request::ImportFile`). `replace_file.rs`
  compares a new file with an imported Assembly and records
  `step_import::replace::Plan`, which pairs parts and placements of both files.
  A DXF holds the face or sketch picked when the dialog opened, or a view of
  the checked parts. For a view `export/drawing.rs` asks the model cache for
  the lines (section 3.14) while the dialog shows, and
  `crates/model-io/src/view.rs` puts them on layers. For a pick
  `export/outline.rs` finds it in the model, `crates/model-io/src/flat.rs`
  reads its outline and which openings go through, `flat/sheet/check.rs`
  compares the finished paths with the solid and says where they differ, and
  `crates/model-io/src/dxf.rs` writes layers of plane curves (`path2.rs`)
  and knows no faces, so a drawing can use it too.
  `drawing_import.rs` of `part-workspace` brings a DXF into a sketch:
  `dxf/read.rs` reads the file into layers of the same curves, `dxf/sketched.rs`
  joins their ends into sketch points and lines, and the dialog writes them
  into the draft of the open sketch, which is also their preview.
- **Flat pattern.** `crates/model-io/src/flat/unfold.rs` reads a finished body
  as a sheet and lays it flat, from the shape alone: `unfold/walk.rs` goes from
  the base face over bends of one axis to every face of that side, does the
  same on the other side, and the outlines of both sides decide what is
  written (`unfold/rim.rs` for the outline). `unfold/share.rs` compares the
  volume with the solid's, less what the notes and doubts tell of. What it doesn't understand is an `UnfoldError`, what may be wrong a
  `Doubt`, both with the faces they are about. Nothing of it is part of a build
  or of `BuiltModel`. The tool (`crates/part-workspace/src/flat_pattern.rs`)
  runs it on a thread of its own per model, base face and K factor, on the web
  on the page (`flat_pattern/sheet.rs`), once a typed K factor rests. It hands
  the view the lines to draw (`Inbox::flat_pattern`, `viewport/flat_lines.rs`)
  and its dialog (`flat_pattern/dialog.rs`) the texts. It saves and writes only a sheet made from the
  model as it is now (`ModelCache::shown_built`), never from a stand-in. The
  choices are saved per body (`modeling_module::flat_pattern`).
- **Builds and notices.** `builds.rs` (the model cache of a project and the
  landing of builds) on `background.rs` of `workspace-kit` (threads, wake,
  exit without the kernel's teardown while build threads still run in it), `build_notice.rs` (the
  "Building" notice and Stop, then "Drawing the new model" while the view
  waits for a mesh, `ViewportState::pending_since`, and the notice of the
  steps left out since the app closed on them, with Build again).
- **Debug driver.** `debug_driver.rs` and `debug_commands.rs`, compiled only
  when `build.rs` sets `cfg(debug_driver)`: native builds with debug
  assertions or the `debug-driver` feature, never the web. Commands:
  `docs/debug-driver.md`.
- **Workspace harness.** `harness.rs` (`WorkspaceHarness`, `#[doc(hidden)]`,
  compiled with the debug driver) opens an empty Part (`part`), or an empty
  Assembly beside an empty Part (`assembly`), of a new project without a
  window and lends its `WorkspaceState` what the shell lends the tab on
  screen. A test in `crates/cadara/tests/part_workspace.rs` or
  `assembly_workspace.rs` runs debug driver messages with `msg`, clicks
  sketch points with `click_sketch` and world points with `click_world`,
  closes and reopens the tab with `reopen`, and reads the data through
  `view`, the history through `project`, whether a dialog shows through
  `has_dialog`, the notice through `notice` and the `dump` lines through
  `dump`. Each action ends with frames that let the camera settle, and the
  open dialog measures a fixed size. Requests to the shell and the tasks
  `msg` returns are dropped. The `ui_*` actions (`ui_msg`, `ui_click`,
  `ui_tap`, `ui_drag`, `ui_move`, `ui_key`, `ui_type`) lay the workspace's
  annotations, dialog and overlays out headless with `iced_runtime`, replay
  the input into them, pass on what no widget takes like the shell, and
  run the messages and widget operations of the tasks they return, and
  `ui_field` and `ui_fields` find text fields' bounds (`value_boxes.rs`).
  `ShellHarness` holds the shell itself (`App`) for its own state, such as
  touch density, and draws a frame of the tab on screen after each
  message. Touch density is process wide, so its tests run one at a time
  (`touch_density.rs`).
  `WorkspaceHarness` takes its modules and kinds as `harness::Kinds` (the
  app's by default), so `crates/cadara/tests/third_kind.rs` runs a kind
  only that test knows through `create`, `create_tab`, `show_tab_of`,
  `send`, `key`, `save`, `load_with` and `thumbnail`.

### 3.10 `icara` (`crates/icara`)

Widgets and theme, depending only on iced and on `sketch-text`, which holds two
of its fonts. `theme.rs` holds the palette, whose pairs of ink and fill
`tests/contrast.rs` measures (`docs/specs/ux-core.md` section 6.7),
the rest are buttons, panels, dialogs and sheets (`dialog.rs`), the
toolbar, the Design timeline (`timeline.rs`), tree rows, tabs, the
suggestion bar, and touch helpers (`pointer.rs`, `hit_area.rs`,
`finger_tap.rs`, `two_finger_tap.rs`, `touch_hover.rs`,
`system_keyboard.rs`). `text_area.rs`
is the field of several lines with an undo of its own. `modifiers.rs`
says which key shortcuts hold, Ctrl or Cmd, also in a browser on a Mac.
`interface_size.rs` wraps the page the shell draws larger (`Size of the
interface`, `docs/specs/settings.md` section 5): iced scales it through
`scale_factor`, the shell keeps the window in pixels of the system
(`App::screen`) and works out the scale and the page from it
(`App::fit_window`), and `web.rs` turns pixels of the page into those of the
browser. `density.rs`
holds what decides touch density, the only place that does: a finger
touched the window this session, the user's setting, a Compact or Phone
window. The shell sets them (`layout.rs`, `lib.rs`) and widgets read
`touch` while they are built. `value_box.rs` (`ValueBox`) is the value
box beside a drag handle, reading its number or typing it, which every
handle's box and a sketch tool's drawn size of one number use. The Width
x Height of a rectangle too small for its own pills keeps its own pill
(`crates/part-workspace/src/draw_size.rs` `joined_size_layer`), which shows both numbers and
types into one of them. `pointer.rs` and `system_keyboard.rs` keep
thread locals. `one_line.rs` keeps the characters that end a paragraph out
of every text field: the fields build their input with its `line_input`,
and `system_keyboard.rs`, which wraps each of them, cleans what is typed and
pasted. On the web, `canvas_clipboard.rs` gives the clipboard events in
`web.rs` a weak reference to the mouse-focused field's selection. The
field takes the edit on its next update if the selection still matches.
Password selections give the page no text. Every field stops at a length
(`MAX_INPUT`, and `MAX_NAME` for a name), below what other peers refuse.
`rows_in_view.rs` builds only the rows
of a long list that its scrollable shows, as the unfolded rows of a placed
assembly need, which may hold a thousand parts. Few tests cover the crate.

`focus.rs` is the keyboard's ring. A control is a stop with a name and a role
(`focus/stop.rs`), an area is a part of the page, a dialog or a menu
(`focus/area.rs`), and `focus/walk.rs` finds them on screen with a widget
operation, so no list of them is kept. `focus/root.rs` wraps the page and moves
the ring. The same walk tells a screen reader the page (`focus/walk/seen.rs`,
`Seen`). On Linux `crates/cadara/src/reader.rs` makes the tree AccessKit hands
to AT-SPI out of it. AccessKit's own thread listens for a screen reader from the
start of the app, and its messages come in through a subscription. The page is
walked after each frame only while an assistive tool asks. `focus/announce.rs`
picks the notices and errors (`focus::alert`) it says by itself.

### 3.11 `occara` and `opencascade-sys`

`opencascade-sys` (`src/lib.rs`) clones and builds OpenCASCADE from
`maximmaxim345/cadara-occt` at the commit in
`crates/occara/occt_commit_hash.lock` with CMake, always optimized. That
commit lies on the fork's branch `cadara/8.0.2`: OpenCASCADE 8.0.2 with
CADara's commits for `wasm32-unknown-unknown` and its kernel fixes. When
`CADARA_OCCT_PREBUILT`, or else `.cargo/occt-prebuilt`, names a prebuilt
archive whose manifest matches the build, it links that instead: CI fetches
one with `ci/occt-prebuilt.sh`, and `cargo make setup` unpacks them into
`~/.cache/cadara-occt`, shared by every checkout, and writes that file
(`ci/occt-fork/README.md`). On Windows it builds OpenCASCADE with
the MSVC runtime of the Rust code, the static one that `.cargo/config.toml`
turns on, and the manifest names that runtime.
`occara` binds it with `cxx` (`src/ffi.rs`) over hand written C++ wrappers
(`cpp/*.cpp`, `include/*.hpp`) and wraps that in a safe API (`src/geom.rs`,
`src/shape.rs`, `src/step.rs`).

**One input, one result.** The kernel hashes shapes by their address, so an
algorithm of it that walks such a map (`NCollection_Map`,
`NCollection_DataMap`) answers in an order that differs from run to run.
`BRepOffset_MakeOffset` does when it offsets with rounded joins, and the
order decides which walls meet first. So `ShellBuilder` hands it a
`steady_copy` (`cpp/steady_copy.cpp`) of the solid, whose faces, edges and
corners lie at addresses picked by their place in the solid. A shape the
solid holds at several places, as the two ends of a prism, gets a copy for
each. The copy follows the map's hash and growth and counts what the kernel
puts into it, so it has to be looked at again with every new kernel version.
It also keeps what the kernel writes into its argument away from the body.
The search for addresses has a bound (`ShellBuilder::MOST_PROBES`), past which
the kernel takes the rest in an order of its own.
`tests/steady_shell.rs` of `occara` and of `modeling-module` guard it.

**What the bridge does on a throw.** Most bridge declarations in
`src/ffi.rs` return `Result`. Each runs inside `rust::behavior::trycatch`
(`include/cxx_wrapper.hpp`), which turns `Standard_Failure`, any
`std::exception` and anything else into an error naming its type, carried
on as `KernelError` (`src/error.rs`). The rest are called through shims cxx
generates without exception handling, so a throw there ends in
`std::terminate`: natively the process aborts, on wasm the instance traps
(the worker is restarted and the build counted toward `Halt::Crashed`, the
page stops and says so, `docs/specs/web.md`). They are meant to be calls
that cannot throw on input the Rust side can pass: clones, accessors, iterators guarded by `more()`, null
checked queries (`Shape::shape_type`, `Shape::is_closed`, `cpp/shape.cpp`)
and `std::vector` pushes, and `Face_edge_ends` returns early on a null
vertex before `BRep_Tool::Pnt` could throw (`Face::edge_ends`). Those
three are verified in the source, the others one by one are not.

**Reading STEP files.** A damaged STEP file crashes the kernel in its own
code, often through a reference to an entity the file lacks, or keeps it busy
for good, so no wrapper can catch it. Every read of a file of the user goes through
`import::away` of `modeling-module`, which asks the hook `AWAY` where an app set one. Only
`checked_step` of `crates/cadara/src/assistants/design/export.rs` reads in the app's
process, the file it just wrote itself. The
desktop app sets `model_io::step_reader::Reader`: `main` starts the program
again with a hidden argument, which it handles before anything else
(`serve_if_asked`). The child takes the bytes from its standard input, reads
them (`import::answer`) and writes what it read to its standard output, as the
bytes `kept.rs` also keeps between sessions. The app loads those
(`Shape::read_binary`). The verdict and what was read are memos of the
`Attachment`, so a rebuild starts no child. An error that says nothing about the
file (`ImportError::may_pass`: no memory, no child) is dropped from them. For a
file whose child was cut off, `operation/import.rs` remembers that (`CUT_OFF`), so
an edit of the part takes the failed step over and starts no child. An import
(`read_ahead`) and `ModelCache::read_again`, which opening a tab calls, forget it.
The latter also lets go of the models of that document the error left incomplete. They
stay until then, so drawing doesn't start the same read each frame. Weighed against that:

- *A child that only says whether it survived, and the app reads the file again.*
  A large file would be read twice, 9 s each time for 49 MB, and the
  app would still run the kernel's reader on it. A crash that depends on where
  memory lies could pass in the child and hit the app.
- *Checks for the missing references before the translation*, in the wrapper or
  the fork. They cover the causes somebody has found, in a reader with hundreds
  of entity types, and neither endless loops nor lack of memory. They
  may be added beside the child, for the web most of all, but can't replace it.

What a child gives up (`step_reader/confine.rs`): on unix it can open no file or
connection and start no process, on Linux and macOS it can use no path either,
and on Linux the system ends it before the app when memory runs out. On Windows
it only crashes without a dialog. It gets no environment
variables but those that say where libraries lie. It catches the
signals of a crash, so the system writes no report that the app crashed. On
Windows a handler that runs before all others ends it with the code of the crash,
since MSVC with the `/EHa` the kernel needs lets `catch (...)` take an access
violation, which then looked like an ordinary error of the file. A program that
reads in its own process ends there too (`EndsOnCrash` in `crates/occara/include/crash.hpp`).
It closes the files it inherited, and ends once its standard input closes, so
also when the app is killed. On Linux it is started from `/proc/self/exe`, on
macOS from where the running program lies now, on Windows from where it was
started. An update may have replaced that file: then the version in the head of
the answer doesn't match, and the read fails. The app bounds the size of each part
of an answer and ends a child that answers nonsense. The hash in the answer is made
by the child, so it guards against a damaged answer, not against a child that
somebody took over: the kernel in the app trusts the shapes in it.

`step_reader/turns.rs` lets reads run at once as far as their files fit a part of
the memory together, in the order they came. It guesses what a file needs from its
size until a read of it told how much its child took (`step_reader/peak.rs`). A read
that has its turn waits for no other one, so all come to an end. `crates/model-io/tests/own_program.rs` starts a
program and its child as the app does, and `ci/release-smoke.sh` has the app that
ships read a STEP file on each system.

A program that sets no hook, as tests, benches and tools do, reads in its own
process. One that reads files of others calls `serve_if_asked` and
`Reader::this_program().install()` first in its `main`. The web sets none, since
its worker may end like a child (section 3.12). Of the other files a user can
bring, STL, DXF, images and fonts are parsed by Rust code. The kernel only
gets the triangles of an STL file once they are checked.

**Where crashes can still come from.**

1. OCCT rarely checks for a null shape or handle, so one that reaches it
   inside a `Result` wrapper becomes a segfault that `trycatch` cannot
   catch. On Windows it does take one, and the app goes on with whatever
   the crash left behind. Only reading a STEP file ends the process there. Some wrappers guard against it (`built_shape`, `Face::surface`,
   `cpp/shape.cpp`). Nobody has checked the wrappers one by one. Range,
   type and not done errors throw: `opencascade-sys` turns off
   `BUILD_RELEASE_DISABLE_EXCEPTIONS`, with which OCCT's Release build
   would drop its `Raise_if` checks. The kernel and the bridge are both
   compiled without `No_Exception` (`crates/occara/build.rs`), since the
   linker may keep the bridge's copy of a kernel inline for the kernel's
   own calls.
2. `occara` turns a caught error back into a panic with `expect` in
   `Vertex::point` (`src/shape.rs`), on the invariant that it hands out no
   null vertex. A panic is caught only natively on build threads.
3. `wasm-libc` stubs `longjmp`, `sscanf`, `vsscanf`, `vasprintf` and
   `strtold` with `panic!` (`crates/wasm-libc/src/lib.rs`). An OCCT path
   that calls one aborts the wasm instance.
4. OCCT uses some allocations unchecked (`Standard::AllocateOptimal` in
   `NCollection_IncAllocator`), and address 0 is ordinary memory in wasm,
   so a kernel out of memory overwrites its own data and can loop forever.
   In the build worker `wasm_libc::end_without_memory` ends the instance at
   the first allocation that finds no memory instead. The page keeps null,
   which `operator new` throws as `std::bad_alloc` and `Standard::Allocate`
   as `Standard_OutOfMemory`, since ending there would end the app.
5. A shape from a damaged STEP file that the reader took can still crash a
   later step, an export or the mesher, in the app's process, or keep it busy
   until Stop. The known cause, numbers that are none or too large, is refused while
   a file is read: each of 40 crashing files among 3500 had one, and no other shape did.
   `is_usable` in `cpp/step.cpp` has the kernel write each solid as text to a stream that
   looks at every number and keeps none. So whatever the kernel can save is looked at, and
   a kind of curve or surface it can't save counts as unusable. The check is
   part of the reader's version (`STEP_READER`), so a change to it drops kept reads.
   A solid that fails stays in its place without faces, as names go by position.
   Shapes skewed by a large number can still keep a build, a fillet or an offset busy.
   `Shape::is_valid` refuses shapes that work, and takes up to half as long as the read.
   `crates/model-io/tests/step_fuzz.rs` builds, meshes, fillets, offsets and exports
   files with random changes, and builds files with odd numbers, to look for other causes.

`Shape`, `Mesh` and the geometry types are `unsafe impl Send + Sync`
(`src/shape.rs`, `src/geom.rs`). `crates/occara/tests/thread_safety.rs`
checks only that a finished `Mesh` reads from many threads. The rule that
makes sharing shapes safe is in section 4.

### 3.12 The web build

The app compiles to `wasm32-unknown-unknown` with real wasm exceptions for
C++. `wasm-libc` (`crates/wasm-libc/src/lib.rs`, mostly `unsafe` exports
and a few `static mut`s, no tests of its own) provides the libc symbols
the downloaded libc++ needs and runs C++ static constructors (`init`). The
libc++ build is downloaded by `Makefile.toml` at a fixed release and checked
against a SHA-256. `crates/cadara/src/web.rs` fits the canvas to the visual
viewport, reads safe area insets, drives a hidden input for the on-screen
keyboard, tells the loading page once the app's first frame is on screen
(`ready`, `Message::FrameDrawn`), and saves when the page hides (`hides`,
`Message::PageHidden`, `App::save_now`). `crates/cadara/src/worker.rs` starts a Web Worker running
a second instance of the same wasm module per open project, sends it build
requests with the view changes since the last one, and ends and restarts
it to stop a build. Every worker loads the JavaScript glue from the copy
`index.html` read at the start of the page (`cadaraGlue`), as the files on the
server may belong to another version by then. When none starts the page does
the work, and `App::tell_missing_worker` asks for a reload. The worker also
works out the lines of views (section 3.14). An Interference check gets a
worker of its own (`worker::check`), which runs `interference::serve`, posts
the reply of each pair and ends with the check or its Stop (section 3.8).

The page and the worker share no memory, since each instance has its own
linear memory, so everything crosses as bytes. A request is the view changes
(`ViewChanges::to_bytes`, `crates/project/src/replica.rs`: JSON of every
data some section of which changed, whole, then the new attachments)
followed by the build key, the halts and the ids of the models the page
holds as JSON (`ModelCache::dispatch`,
`crates/model-cache/src/remote.rs`). The worker applies them to its replica
(`Replica::serve`), builds, and replies with the entries it built, sources
first, in messages that each end after a part the page lacks: the kernel
compound with the named subshapes
(`crates/modeling-module/src/transfer.rs`), the mesh of a part asked for
itself (`model_mesh::rich_mesh::mesh_with`) and the record of what the
build read. A model the page listed and the worker still knows is only its
id there, and an assembly only its placements. Both
directions post a `Uint8Array` whose buffer is transferred, not copied, and
each side copies it into or out of its own wasm memory. The page decodes the
messages over several frames (`take_parts` in `worker.rs`,
`ModelCache::land`), keeps the entries once the last one came and checks the
reads against its own views like a build of its own. On the desktop none of this happens: build threads
share the page's memory and take the `Arc<ProjectView>` and the built
models directly. `crates/cadara/index.html` refuses browsers without
wasm exception handling (exnref) or WebGL 2 or WebGPU. It sends download
progress and the position of the mark in the first frame to `loading.js`,
which draws the loading animation in its own worker. While another tab
blocks the database upgrade, the browser store marks the loading page
with `data-storage-blocked` to show the instruction set by `web::install`.
The website, web package and single HTML build all inline that script. CI runs
`cargo make test-wasm` (`.github/workflows/test.yml`) and
`ci/tests/test_open_page.py`, which deploys another version under an open page of
the built app and waits for a model from its worker.

A [release](release-workflow.md) builds every package and the web app from
one commit and deploys the web app to cad.hinagata.app, together with the
Flatpak repository and `release.json`, the list of downloads the website
reads. For that deploy `ci/assemble-web.py` gets `--site` to add
the website's Privacy and Impressum links. App settings offers the links
when `web.rs` finds them. The [website repository](https://github.com/maximmaxim345/hinagata-site)
assembles assets from `site/` at a selected revision and renders the
Impressum. Only that repository needs the operator's contact details.
CADara recovery stays on the original GitHub Pages host so the old editor
can read its browser storage.

`std::time::SystemTime::now()` and `Instant::now()` panic in the browser. The
wall clock is `project::now_wall_clock` and a timer `iced::time::Instant`.
`crates/web-check/tests/` drives the shell in a browser through
`cadara_lib::web_harness`, which the feature `web-harness` of `cadara` adds in
place of the page's start function. It is a crate of its own since
`wasm-pack test` builds every test of a crate and those of `cadara` are native.

### 3.13 Caches and what bounds them

- **Model cache** (`ModelCache`, `crates/model-cache/src/lib.rs`), one per
  open project: the build used last of each data and build kind asked for
  by tabs, instances, thumbnails or export, plus the eight older builds used
  most recently across the cache (`OLDER`, `drop_oldest`).
  `ModelCache::retain` drops the entries of data the view no longer holds
  and of session states it no longer shows. Each entry keeps the
  `ProjectView` it was built on, and views share every data alike in them
  (section 2), so an old view that lives as long as the entries built on it
  costs the data changed since.
- **Shelves of assistants** (`Shelf`, `crates/model-cache/src/shelf.rs`), one
  per branch of an approval (and one for a Revert). The window takes from all
  in use and from the three retired last (`RETIRED`). Every call of a grant
  works on a disposable cache, whose builds and walks stay on the shelf for
  the next call, bounded like the window's cache. The window takes any build
  it lacks from its shelves, but for one that leaves out a step or could not
  read a file, which each cache tries itself. The other way there is one look
  per approval
  (`ModelCache::begun_of`), when the person approves: the plain builds the
  window showed of the shared design on its branch. No draft, no override by
  itself, no build of another branch, not even one that would hold, and no
  walk. The approval keeps this `Begun` until its last grant ends. The
  first branch and every idea from the shared design begin with it
  (`ModelCache::shelf`), and an idea from another branch of the assistant
  begins with the shelf of that one (`ModelCache::shelf_after`), which holds
  only what the assistant built itself. Nothing an assistant can cause looks
  at the window again: not a new idea, not a deleted branch, not steps left
  out or built again. So neither a result nor the time a call takes tells
  whether another branch holds what the assistant tries. What the user changes
  while a grant stands is built again for the grant, and a step the user
  stopped is left out in the window only (`ModelCache::shared_halts`).
  One case still tells: the window has no finished model to lend of a part
  that holds a step stopped on another branch with the same values up to it.
  An assistant that guesses all of them on the shared branch sees its first
  look cost one build more, once the user showed that branch and approved
  again.
  `ModelCache::work` counts builds, walked steps and meshes of the window and
  its shelves together, and `work_once.rs` compares them for right and wrong
  guesses.
- **Walks ahead** (`Ahead`, `crates/model-cache/src/ahead.rs`), one per
  approval that may edit, held by its `Begun` and its shelves. The first look
  at a part has it walked in the shared design, from nothing and whatever the
  window holds, since a walk lent by the window would tell what it built last.
  One part at a time, behind the other build threads (`Background::spawn_behind`).
  An edit borrows that walk like one kept on a shelf and waits only for the
  steps they share (`WalkCache`). A part that still waits its turn is walked
  at once when an edit needs it. The walks of the four parts used last are
  kept, about 20 MB for one of 62 steps, and a look has each part walked only
  once. They end with the approval, and with their part on a branch the
  assistant works on itself. A step that never ends keeps the thread of its
  walk also after that, and an edit waiting for it keeps its worker. The walk
  is made even when the person stopped that step, since leaving it out would
  tell of the Stop, which may have been on another branch.
- **Builds of visited points** (`Copies`,
  `crates/model-cache/src/copies.rs`), one bound for all open projects: the
  builds only History's copies used, at most 96 and at most 384 MB, 128 MB
  on the web, those used longest ago going first, until the last tab of a
  project leaves History. A build counts with the faces no other kept build
  holds, its names, the mesh a part asked for itself arrived with from the
  worker and, on the web, the source meshes the page makes of the parts it
  places, each once for all builds placing it, estimated from
  their numbers (`Size`), as the kernel tells no size.
- **Walk cache** (`WalkCache`, `crates/modeling-module/src/walk/cache.rs`),
  one per part, kept by the model cache: the walk state after each step of
  the last walk that kept its steps, so it grows with steps times model
  size. Most of a state is its names: a step that changes none, such as a
  sketch, shares them with the step before it, and one that does copies the
  table but shares each name and the subshapes of those it left alone
  (`NameRegistry`). A state keeps the table without its lookups, which
  resuming makes again (`StoredNames`). Sketches, the faces of bodies and
  their outlines are shared too, so a step keeps little beyond what it
  changed. A plate of 200 steps with 100 bosses takes about 20 MB. Dropped with the
  part's data (`retain`) and on Stop (`ModelCache::stop`).
- **Mesh cache** (`MeshCache`,
  `crates/model-mesh/src/mesh_cache.rs`), attached to the
  model cache: the meshes of the models shown last, at most `KEPT`, and of
  those nothing else holds at most `KEPT_BYTES` (256 MB, `RichMesh::size`),
  a mesh whose model nothing else holds dropped. The meshes of placed sources
  count in the same bytes, each once however many kept meshes place it, and go
  with the mesh placing them or, when none does, those used longest ago first.
  Those the last mesh was made of stay, as a drag inside a placed assembly
  needs them at each step. It doesn't keep the models of sources, whose meshes
  go with the next mesh asked for once those are gone. A placed mesh copies the
  triangles of every instance, and the name of each of its faces and edges.
  The names around those stay the ones of the source, with the path of
  instances to put before them (`NamesAround`), as each side of a gear names
  its caps and a cap name holds the whole outline of its region. 300
  placements of 19 plates make a mesh of about 160 MB. The mesh on
  screen and the one before it, which the view still holds while the next is
  made, stay whatever their size. A dropped placed mesh made again moves the
  source meshes into place, a dropped mesh of a part is meshed and named
  again from its shape. A model that only starts or stops standing in for a
  build keeps its mesh and its ids. The parts of a placed mesh share those
  source meshes (`MeshPart::mesh`), so the scene reads them without a copy. A
  part that lies where one of the kept meshes shows it, found by
  `MeshPart::key`, is copied from there (`RichMesh::copy`) and shares its
  edges and the names of its faces (`FaceNames`), so a drag places only the
  parts it moves. The page does the same with the parts the Web Worker sent.
- **Meshes kept with a model** (`BuiltModel::derived`), only on the web: the
  worker keeps the mesh of a part asked for itself, the page the bytes it came
  as. A landed assembly
  places the parts and assemblies the page already keeps where they hold the
  same as the ones sent (`Reader::take_sharing`), so its older states share
  them. A body placed on its own is a model of its own and is not shared.
- **Compute graph caches** (`ComputationCache`,
  `crates/computegraph/src/lib.rs`), in each tab's viewport
  (`ViewportPipelineState`, `crates/viewport/src/pipeline.rs`): the last
  output of every node, dropped once a node leaves the graph.
- **GPU buffers** (`RenderPipeline`,
  `crates/modeling-workspace/src/viewport/rendering.rs`), one per window in
  iced's shader storage and shared by all tabs: the face buffers of the
  surface stage (20 bytes per vertex and 12 per triangle) and the edges of the overlay layer for the mesh drawn and
  the `KEPT_MESHES` drawn before it, for undo and tab switches, and the
  overlay layer's copy of the shown mesh's positions and indices for its
  tints and veil, which takes the pieces of the mesh shown before that
  neither changed nor moved and copies the rest (12 bytes per vertex and
  per triangle, 13 MB on a coil of 718,468 triangles). The buffers of the
  sketch being edited, the idle sketches and the datum planes stay while
  the sketch draw data, the view state and the view's bounds they were
  built from stay equal (`SketchMemo`, `viewport/sketch_memo.rs`), so a
  frame that changes none of them, such as a refining ray traced frame,
  builds none again. The memo keeps a copy of the view state, which holds
  the last shown model, until the next frame draws a viewport or, on a
  frame that draws none such as on the Projects page, until
  `RenderPipeline::trim` drops it.
- **Value layouts** (`LayoutMemo`,
  `crates/modeling-workspace/src/viewport/layout_memo.rs`), in each tab's
  view state (`Tools::layouts`) and shared by its clones: the last four
  layouts of the dimension values with a copy of all they were made from.
  A layout is used again only when every input is equal, so it never
  changes where a value sits. It keeps more than one because values
  without a clear spot can take turns on the spots there are. They go with
  the view state of the tab.
- **Text widths** (`text_width`, `crates/icara/src/ellipsized.rs`), one per
  thread: the widths of up to 4096 texts by text and size, all dropped when
  a font loads or one more would not fit.
- **Reference images** (`ImageRenderer`,
  `viewport/overlay_layer/reference_images.rs`), one per window: the texture
  of each image file an open document shows. A missing one decodes away from
  the drawing thread, one file at a time (`Decode`, `reference_images/decode.rs`): on a
  native thread, or in a Web Worker started for the file and ended with it, which frees
  what decoding took. A file dropped while it decodes ends on its thread before the
  next one starts. The levels, the first of them the full size image unless it is
  larger than a texture can be, keep the channels of the file and are scaled row by
  row (`decode/scale.rs`), with the same pixels as the `image` crate gives. They
  land cut into strips, which asks for a frame with `appearance::refine`. Each frame
  then uploads up to 16 MB of them (`Levels::next_parts`) and asks for the next, and
  the view draws the image's outline until the last one. Pixels lie in a `Buffer`
  (`decode/buffer.rs`), memory from the system instead of the allocator, since macOS
  keeps every large block the allocator frees. On the web the strips stay outside the
  memory of the page's program, which never shrinks, until their frame. A file that
  does not decode leaves its reason in `Outbox::unread_images` for the panels.
  `decodable` refuses a file by the size in its header before anything decodes.
- **Images for assistants** (`KeptImages`, `reference_images/decode/kept.rs`), one for
  the whole app and native only: the reference images the pictures of assistants drew
  last, with at most 2048 pixels on their longer side and 128 MiB in total. It is not in a
  model cache because each call of an assistant has one of its own. It holds the files
  weakly, so an image goes with the last project that has its file. Decoding takes turns
  with that of the window. Once a call ends early, no further image decodes for it.
- **Ray tracing** (`rendering/tracer/`), one shown scene per window.
  The portable backend builds a bounding volume hierarchy (BVH) per
  source mesh and a tree over its instances on a native thread or in a
  Web Worker. It keeps the sources of the latest build by id. At most
  one build runs. A stale reply starts a build of the latest scene.
  A native job keeps its worker alive until it replies. The window holds
  a weak reference to that job while the tracer is closed, so switching
  back during a build reuses it. Closing the web tracer stops its worker.
  On worker failure the same builder runs locally. Metal builds native
  acceleration structures on the GPU and retains the resources in use
  until their commands finish. A scene without faces uploads only its
  finishes and keeps the BVH or acceleration structures of the last
  model: the tracer clears the light instead of tracing, draws the studio
  backdrop and stops after one sample.
  The tracer keeps two frames of unfiltered
  light and surface history. During motion the camera reprojects matching
  surfaces. The tracer reuses less light as the view angle changes,
  especially on polished surfaces. It adjusts the spacing between rays
  to the time recent submissions took and follows up to four bounces.
  At rest it follows up to eight. The first stationary frame starts a fresh
  full-resolution average. A variance estimate lets quiet pixels skip
  samples. The spatial filter reads the average without changing it.
  Changes to geometry, materials, clipping, the studio or viewport discard
  history. Returning to Modeling releases the frame images, and on the
  portable backend keeps the prepared scene while the modeling view shows
  the same geometry, so a switch back skips the BVH build. Metal, which
  builds its scene within the first frame, and other geometry release the
  tracer. The pipeline also releases it in `trim` after a frame without a
  viewport, for example on the Projects page.
- **Source meshes** (`scene::SourceMesh`, `crates/scene/src/geometry.rs`):
  the `f32` positions, normals and face spans of a placed part's mesh, made from the
  kernel's mesh on first read. Kept
  while a `Geometry` holds them, which is while the scene graph holds a
  mesh, and found by id by the next `Geometry` (`KEPT`), so a mesh landing
  with the same parts reads none of them again. The rasterizer never reads
  them.
- **Kept replays** (`Project::replays`, `crates/project/src/replay.rs`): one
  replay of the whole log for each of the `LINES` branches viewed last,
  extended in place, rebuilt by `Replay::full` (section 2). The replay of a
  branch left a while ago goes on over what the others wrote meanwhile. One
  more goes up to the point of the history looked at last, for a copy of it
  or the next point to go on from (`Replays::below`). All go
  when entries leave the log or the user changes. The review of a merge and
  the edit times of the documents read them too. Each keeps the key and mark
  of every entry (about 60 bytes each) and, once a session wrote an Undo or a
  Redo, the walk of that session. `Project::history` keeps the walk of the own
  session, which says what Undo and Redo would reach next.
- **Followers** (`Follower`, `crates/project/src/follower.rs`), at most one
  per open project others write into: a second copy of its log and a replay
  of its own, kept until nothing arrived for 10 seconds (`KEEP`).
- **Replay snapshots** (`Project::snapshots`,
  `crates/project/src/snapshots.rs`), in memory only: the state replays
  reached at points of the log, per branch and viewer, for at most `LINES`
  of them, and as many lines again for the read only copies of History
  (`browsing`), first copied from the project's own line. A view at any position, the tip after an Undo included, replays
  from the newest snapshot whose entries it applies alike, by a hash of
  their keys, so it equals a replay from the start. A view drops the
  snapshots below it that it cannot start from. Kept: positions on a grid
  spaced `GAP` entries apart near the tip and the last view before it,
  doubling with the distance, at most `KEPT`. Snapshots share each data
  that is alike behind an `Arc`, so one holds the data changed since the
  snapshot before it. Only their count is bounded, not their bytes: at
  most 512 snapshots (`KEPT` times `LINES`, twice) and the replay of the tip. An
  editing session alone keeps about 10 to 25 versions of the data it
  edits, and a synthetic project of 250 KB whose every entry changes all
  of it keeps up to 64 MB (debt 13).
- **Thumbnails** (`Thumbnails`, `crates/cadara/src/thumbnails.rs`): one
  image handle per project folder and data whose thumbnail was loaded or
  rendered, showing the branch its project has open and dropped when the
  project switches, and the files under
  `.library/thumbnails/<project folder>`, one per data and branch, removed
  with the branch. A copy of a project and an import
  keep the ids of its data, so a cache shared by projects needs the folder in
  its key. The files of older versions lie in `.library/thumbnails` itself,
  shown on Main until the project renders its own. It shows the model the data builds
  to, unless `KindWorkspace::thumbnail` draws it, as for a drawing. A note beside each file names what
  it shows by `model_cache::Content`, a hash of the persistent data of
  everything its model is built from and the colors its bodies draw in, so
  comments ask for no new one. The
  listing holds the content of every document (`ProjectCard::contents`), also
  in `card.cache`, so `App::renew_thumbnails` finds the outdated thumbnail of a
  closed project without opening it, and only the render job replays the log.
  The listing also holds the group of each document (`document_order.rs` in
  `workspace-kit`), which tells the main assembly, and
  `ProjectCard::main_document` picks the one a card shows. `App::on_card`
  goes on to the next by standing only once those before are known to have no
  thumbnail, and until then the card keeps the one it showed last.
  Raise `LOOK` in `thumbnails.rs` when thumbnails look different or another
  kind starts to have one. A job stays in the app until a render worker is
  free, and only then `App::next_job` picks one, so the rows that came into
  view meanwhile (a sensor on each row that waits) go first and
  `App::user_waits` can hold all of them back. In the browser an assembly's
  job first hands out one job per part (`Job::parts`), as the Web Worker of a
  project answers nothing else while it builds. After every message
  `refresh_recolored` compares the materials of the open project's view with
  those of the view before (`materials::recolored`) and renders the parts
  showing another color with every assembly placing them.
- **Card facts** (`CardFacts`, `crates/cadara/src/card_facts.rs`): per
  open project when each document was last edited, which have a draft and
  what group of the list each is in, read from the whole log once per
  `ProjectView` for the Projects page, and whether it lists several
  branches, for the title box and the tabs.
- **Interference results** (`Kept`, `crates/assembly-module/src/interference.rs`),
  one per tab's `Analysis`: the pairs of the last check and older ones up to
  1000 in all with their overlaps, and the boxes of the last 1000 bodies,
  both pruned of sources that are gone.
- **Boxes of models** (`BuiltModel::enclosing_box`,
  `crates/modeling-module/src/built_model.rs`): the box around a built model
  in its own frame, kept with the model from its first use. Interference and
  the arrows of the Explode dialog turn it into place. Two other boxes
  have separate lazy caches. `BuiltModel::bounds` measures the exact shape.
  `bounding_box` can include the triangles and their padding. Reading one
  never supplies the value of the other. The caches start empty after a
  clone or a transfer from a worker.
- **`SELECTED`** (`crates/assembly-module/src/build.rs`): the body models of
  placed bodies, pruned of parts only it holds (section 3.4).

Only the meshes of the mesh cache and those kept with a model have a bound in
bytes. Every other bound is a count of entries or the lifetime of what holds
them. Nothing in the code knows how much memory the device has.

### 3.14 Lines of a view (`crates/view-lines`)

`Solid::read` copies the triangles, normals, faces and edges of one body out
of the kernel, once for all directions and places. `Work` takes such solids,
each borrowed with a rigid placement (`Placed`), a `Frame` (which way the
sheet's right and up point) and `Options`, and makes `ViewLine`s of them:
lines, arcs, ellipses and polylines in millimeters, each visible or hidden,
an edge, a smooth edge or an outline, and with the one edge or face it
shows. `Work::with_trails` adds lines through points in space, the trails of an
exploded view, which the solids hide and which hide nothing. The DXF export of a
view and the views of a drawing use it. `Options::axes` adds the axes of what is round and
seen from the side (`src/axes.rs`), which nothing hides.

`Work::cut_open` makes a section of it (`src/section.rs`): a plane square to the view takes away
what lies before it of every solid that has a `Hatch`. It works on the triangles like the rest,
so the kernel cuts nothing and a section costs about as much as a view. The triangles
the plane crosses give the outline of each cut face, whose lines name the face of the model they run
along, and the hatching fills the outline by the even odd rule. The cut faces hide what lies
behind them, solids without a `Hatch` stay whole, and `SheetCut` of `model-cache` picks how each
part is hatched.

`ModelCache::view_lines` (`crates/model-cache/src/lines.rs`) works out the
lines of bodies, of placed instances, of all of a built model or of an
assembly as a view on a sheet shows it, apart or without some parts (`ViewParts`), where the
cache builds, reading a part that stands in several places once. It gives an `AskedLines`
that holds them once they are there. Dropping it stops the work. One async
loop (`LinesTask::run`) serves all three places, asking its caller every few
milliseconds whether to go on:

- natively on a thread through `Background`, which wakes the app when done
- on the web in the project's worker: `Replica::lines` takes the changes of
  the view like a build request, and `serve_lines` in
  `crates/cadara/src/worker.rs` lets other messages in between two slices, so
  a build or a word to stop never waits for the whole view
- where asked, in a cache without either

The lines cross from the worker as JSON. A worker that dies while someone
waits for lines takes them with it (`LinesError::CutOff`), and the builds
that waited are sent again without one being blamed
(`ModelCache::replica_died`). Only reading the triangles of one solid can't
stop halfway.

- **Steps** (`src/work.rs`). Project the vertices, collect the triangles
  that can hide something, put them in a flat grid (`grid.rs`), collect the
  candidates (`edges.rs`, `outlines.rs`), cut each where a nearer triangle
  hides it (`cut.rs`), drop what lies on a line that counts more
  (`doubles.rs`) and write the rest as curves (`join.rs`), joined where they
  go on within one edge or face. `Work::advance` asks its caller after every
  fraction of a millisecond whether to stop, and goes on where it stopped.
- **Placement.** Each solid gets a `Sheet`, the sheet's directions turned back
  into its own coordinates. So a moved part, an exploded view or the same part
  twice needs nothing read again.
- **Options.** Smooth edges and hidden lines that are off are left out before
  doubles are dropped, so a caller asks for what it shows and doesn't filter:
  a smooth edge that is on takes the place of a hidden edge below it.
- **Exact curves.** Straight edges, circles and the outlines of cylinders,
  cones and balls are drawn from their formula. Other edges follow the
  kernel's curve (`Face::edge_curve_points`), other outlines the triangles
  and their normals.
- **Tolerance.** An edge lies on the triangles of its own faces, so a
  triangle hides only what lies behind its plane by more than a slack: 0.0001 mm
  within a solid, whose triangles share their corners, and between two
  solids how far both sets of triangles were measured to lie off. A line on
  the brink of its face is tested a small step outside it.
- **Same everywhere.** The same `Solid` gives the same lines on every
  platform: trigonometry comes from `libm` (`src/math.rs`) and `clippy.toml`
  refuses the platform's. What `Solid::read` gets from the kernel, the
  triangles, axes and points on curves, differs between platforms.
- **Known limits.** All lengths are absolute: a gap or dash below 0.05 mm is
  dropped, and so is one of two lines closer than 0.005 mm plus how far their
  chords lie off, up to about 0.03 mm for round ones. On a part of a tenth of
  a millimeter that shows.
- **The kernel's routine** (`occara::hidden_lines`, `HLRBRep_Algo`) is only
  there for `tests/kernel.rs` to compare with, which lists the kernel's
  known mistakes. It can't be stopped, takes many seconds on a coil and
  shows lines through parts that touch. `tests/opposite.rs` needs neither the
  kernel nor a record: a view from the other side draws the same lines.

### 3.15 AI assistants (`desktop-mcp`, `cadara/src/assistants`)

A client starts `hinagata-mcp` over stdio. The binary uses `rmcp` for MCP
discovery, schemas, calls and results. Its library has the local transport
and the request types the window accepts. Neither needs the project store,
the CAD kernel or an iced application. The native shell only starts accepting
connections on request in the box of [assistants](specs/mcp.md). No helper, listener,
grants or polling subscription are needed for ordinary startup or the web.
The same box shows the command of this install (`setup.rs`), for
a Flatpak the one that starts the helper inside the sandbox.

The helper answers `capabilities` locally. Its `server/discovery.rs` embeds
one [inventory and guide per area](../crates/desktop-mcp/catalog/README.md).
Detailed tool lookup and `tools/list` use the same `server/tools.rs` catalog.
The four editor guides can describe one action or a whole operation. In a
guide too long for one reply, the longest actions only name their inputs.
A catalog row names the commands behind it, and the tool and access it
serves follow from them. `desktop-mcp/tests/catalog_commands.rs` fails for
an open command without a row and for a row without its command.
For a constraint, the caller can ask for just one relation. That filters
the generated schema and keeps its enclosing operation intact.
The `schema` feature of `design-commands` derives the shapes from the Rust
types and adds the bounds and conditions in `schema.rs`. The two batch tools
derive their compact action and field lists from those schemas. After
selecting the requested actions, discovery shares a `$defs.target`
definition wherever two or more fields accept a UUID or alias. That
keeps complete discovery replies, including the text copy, under 64 KiB.
`design-commands/src/named.rs` checks the string tags before Serde
selects a variant. Adding an action cannot change the meaning of an
earlier request through an enum index.
For compact replies `server/compact.rs` removes repeated or unrequested
fields after the window has checked the result. A retry can get the full
reply. The window always verifies complete picks and retains full receipts.
When the window answers no more than that a call is invalid, `server/faults.rs`
checks the call against these schemas and names the field that does not fit.
These descriptions never read a project or identify a connection. Only
`status` reports live access. The window does not accept a discovery request.

1. `transport` accepts a bounded channel per helper on a private Unix socket
   with peer credentials on Linux and macOS, or a local, logon-restricted
   named pipe on Windows. The window assigns the channel identity and matching
   label. Account checks do not identify an assistant. The window makes the
   user choose an open, locally owned project for each live channel. Multiple
   conversations using the same stdio process share its access. On macOS
   a 64 KiB send buffer lets a reader drain even a full image reply within
   the transfer deadline at the window's normal polling rate.
2. `assistants.rs` has the connection controls. `assistants/request.rs` has
   the card that is the only way to grant access, and the one of an assistant
   that is done. A press on it carries the connection, project and access that
   were drawn, and does nothing once one of them changed. The button and menu
   of `share.rs`, which the web build has too, only lead to the box and the
   card. `authority/host.rs` connects
   them to the window's open projects. `authority.rs` pins a grant to the
   project instance, user, branch, access and channel. View and Own branch
   start from the chosen branch. Main requires confirmation of the original
   main branch by its current name. The grant and read revision live in this
   window only. A tab change never retargets them.
   `authority/branches.rs` holds the `Approval`, one `Grant` per branch. Own
   branch can add branches, which the window makes itself from the shared state
   or from a branch of the same approval. Its `Grant` is made on a replica
   first, so no branch reaches the project without one. All that was issued (revision, picks,
   request IDs, job, export, last write) lives in the `Grant` of its branch, so
   none of it can be found from another. `begin` writes the branch into the
   call, and `finish` uses that one, whatever is current by then.
3. `policy` decodes the limited operation again in the window. A counted
   kernel worker runs `design` on a disposable `Project::fork_with_files`
   with an assistant author. Only referenced attachments added by
   effective edits on this branch supply bytes to the worker. Its model cache uses the native build notes,
   respects halted steps and keeps its builds on the shelf of the grant
   (`Shelf`, section 3.13). A preview and its write plan as the same user
   (`planner` in `authority.rs`, made of the grant, its branch, the revision and the operations), so the steps they add have the same IDs and
   share their models. The checks of sizes go on from the same walks
   (`Trials`, `crates/model-cache/src/trials.rs`), and the steps between the
   operations of a batch are built without a mesh (`ModelCache::between`). A model image comes from a fresh mesh and the
   thumbnail renderer. For `render`, `design/render.rs` projects the shown
   leaves into a temporary orthographic frame, preserving placement paths
   and body membership for focus. For a saved exploded view, the inspector
   validates the steps against the built Assembly with the same check as
   drawing views. It passes the temporary placements from `BuiltAssembly::apart`
   to the renderer. The model in the cache stays assembled, so measurements
   and later renders keep their usual coordinates.
   The reference images of a Part are drawn between its bodies
   (`design/render/photos.rs`, `thumbnail/pictures.rs`). The renderer asks for an image
   only once it knows that some of it shows and what it costs, so nothing else decodes.
   Which ones the person hides is read from the window's project, since the fork has no
   user state of theirs: `scope::hide_images` in `begin`, and `scope::still_shown` again
   in `finish`, which refuses a picture that shows one hidden meanwhile.
   The same software rasterizer limits
   work for crops and hatches cuts where the nearest kept surface faces
   away, as in the viewport. For long, thin triangles, the rasterizer
   charges for clipping each scanline and testing the remaining samples.
   Before skipping samples it verifies the nearest one with the same edge
   test as the drawing loop. To outline a visible step between parallel
   surfaces it compares the planes of adjacent samples. A tile includes
   a one-pixel margin for that comparison, trimmed before encoding.
   No workspace camera or window is involved.
   Only the approved branch supplies results. The client
   sends no changes, log entries, paths, attachments or UI commands.
4. Parameter edits use `PersistentData::settled` and rebuild the Part.
   A literal one-sided Extrude edit uses `ExtrudeChange::SetExtent` on
   the identified step and preserves its direction. Discovery, preview
   and delivery share the eligibility check in `design/extrusion.rs`.
   Comments go through `annotations::write_change`. A preview discards its
   trial. For a write, `authority/changes.rs` checks the resulting entries
   against the operation and tries the complete delivery on a replica.
   On the app thread the live grant and the effective branch revision must
   still match before returning data or accepting work. A write hands out the
   revision of the state it left when the host holds exactly its entries, so
   the next edit builds on it without a read. `authority/expiry.rs` keeps what
   ended a revision and words the refusal. A retry of the latest successful
   write can return its result without adding entries. The replies of a batch
   follow it in a session of the assistant itself (`authority/replies.rs`),
   part of the same delivery, and `authority/review.rs` puts what was asked
   beside each result. `authority/unread.rs` counts the open threads
   with something the assistant has not read, per branch, and what it read on
   one branch counts on all of the `Approval`. `authority/start.rs` counts the
   comments people add to the shared branch since the approval, the only
   thing a grant tells of a branch it does not cover.
5. The window uses `Project::receive` to preserve the host's session and Undo.
   It refreshes outdated views and lets autosave pick up the new log entries,
   without switching the user's branch or replacing drafts. A stopped
   connection loses its pending results. Dropping the `Worker` of a call, also
   of a cancelled or expired job, ends the builds of its cache before their
   next step (`ModelCache::stop_builds`). Its thread still counts toward
   the concurrency limit and safe kernel shutdown until it finishes. A call
   that runs for 45 s goes on as a job of its grant (`Authority::overdue`).

6. `authority/scope.rs` retains issued selection tuples and evidence per
   branch of a grant. Branch History, a step that crashed or builds again and
   changes to committed file availability expire reads, selections and staged
   jobs. The window
   also checks buffered replies before flushing more bytes.
   `authority/jobs.rs` binds ordered chunks and cancellation to one
   request. Finalization runs the same `design/batch.rs` as a direct call.
   It checks intermediate edits on a private trial, replays the ordered
   transactions into one change and compares dependent diagnostics.
   Picks on placements are looked up in the state the batch started from.
   The worker checks the exact delta. The host checks the entire reply
   size and tries delivery on a replica before its final live check.
7. For editor operations `design/batch/planner.rs` resolves aliases in the
   scope of a document, or of a part modeled in it, and runs the four
   planners in `design-tools`
   on successive views of a private replica. It replays their transactions
   together and compares the resulting data and dependent diagnostics.
   `authority/typed.rs` checks the ordered groups before delivery.
   It refuses a command `Action::exposure` reserves, which the schema and
   discovery already leave out. `typed/permissions/effects.rs` then compares
   each planned transaction with what `design_tools::effects::of` declares
   for the command: the document, data, item, field and, where the command
   states it, the value. A command on a parameter of an Assembly also
   declares the parts modeled in it that read the parameter, each with its
   own allowed writes. Only a part that lives in the document of the grant
   counts. When a formula to rewrite is in a part another document owns, the
   command is refused. The material library belongs to no document, so
   the checks, Revert and the list of affected documents ask
   `design_tools::BranchLibrary` whether a change is about the library of
   this branch, and nothing else without a document fits it. Only the four
   commands on materials declare writes there. A deleted material also
   comes off bodies of other documents, which `Effects::cleared` lists,
   and those Parts take nothing but that. `part_edit::plan_library` plans
   the four through `materials::MaterialDraft`, the draft of the Material
   dialog, and the window plans them again and compares every write.
   For any other command `design_tools::edited` finds the one data it
   writes, for the planner, the declaration and the reads: the primary data
   of the document or the part its Assembly lists under `inline_part`. So
   one operation never writes an Assembly and models in its part, while a
   batch can do both in turn. History sees no operations, only the writes
   in a row. `typed/permissions/receipts.rs` therefore takes a model step
   in such a part only when the last parameter edit of the Assembly has
   written all its texts, and checks it with the parameters around the part
   at that point. Which texts a part gets, or that the edit is refused for
   it, says `written_into` (`crates/assembly-module/src/tool/parameters.rs`)
   to the tool and to History alike. New data comes only with
   `create_inline`: `Effects::created` names it, and `parts_come_whole`
   (`typed/permissions.rs`), which History asks too, takes a `CreateData`
   only with the entry in the list of parts and the placement right after
   it. Revert deletes that data again when nothing since writes, places,
   shows or comments on it. The planner has no part in the
   comparison with the declaration and a
   transaction nobody declared is refused. The checks after it take only
   the `Declared` group it hands out. They plan sketch commands, most solid
   steps, parameters, new sheets and edited views again and compare every
   write. A command on an Assembly is planned again on a replica that holds
   the groups which passed so far (`assembly_edit::writes`), and its writes
   have to be the same in the same order, with solved positions and joint
   values. Without the planner they compare the size and the count of picks
   of a fillet, chamfer or shell, rebuild overrides and exploded steps, and
   look up formulas and the picks of joints. Two things stay the planner's
   word: the plane and size of `through_hole`, and the places, numbers and
   measures in a drawing outside new sheets and edited views. For those the
   window only proves which items and fields are written. The tolerance and
   the own text of a dimension are not among them: the command states both,
   and one it does not state can only go.
   `typed/permissions/profiles.rs` reconstructs polygons and slots with
   the same geometry builders as the planner, using the recorded sizes
   and IDs. It checks a sketch pattern by its own fields and by what the
   tool of patterns takes as a line, a center and a curve, a deleted
   polygon by what goes with it and a copied polygon against those its
   sketch had before the batch. `design/batch/unproven.rs` tells the
   assistant why a move or copy cannot be checked that way. A batch of
   literal Extrude changes keeps its separate validation path.
8. For each batch the new session's user UUID derives from the project,
   branch and request UUID. This lets History recognize a past edit after
   reopening without saving access credentials or changing the format.
   `authority/revert.rs` checks the entry and its original History heads,
   compares later effective edits and builds a compensating change for
   the designer. A session marker grants no permissions. Afterwards every
   formula of the project has to read the parameters it reads now, or again
   those from before the edit (`authority/typed/reads.rs`). Otherwise the
   Revert is refused, as a name can find another parameter by then. A
   formula a sketch keeps of a deleted dimension may also find none.
9. `authority/export.rs` holds one expiring export request and its locally
   chosen destination inside the grant. `design/export.rs` builds STEP
   products, meshes or drawing pages from the scoped replica with the
   desktop export code. For STEP the worker checks the size before it
   reads the bytes back through `occara::step`. A concurrent read, including
   one from building an imported part, can leave the translator busy.
   Only then does the worker retry the write while the approval is live.
   It checks cancellation and expiry between attempts. The worker and the
   chosen folder share a read watch. Dropping the folder stops the kernel
   read without keeping the destination alive. The worker counts solids in the
   exported products including repeated placements and checks the returned
   count, skipped geometry, closure and validity before staging the file.
   Mesh exports use the complete model at Medium
   quality in millimeters, in binary STL, 3MF or OBJ. The picker runs
   separately from connection polling. Its result has to match the
   pending request even if the native dialog outlives that connection.
   The worker stages a private file through the approved
   directory handle while the window continues to accept cancellation.
   Staging shares the export dialog's shutdown counter. Revocation and
   window close remove the temporary name even during a blocked sync.
   The window checks the grant, revision, directory identity, liveness
   and expiry again, then links it into place without replacing a file.
   Only a receipt goes to the client. Before each partial reply resumes,
   the window checks the generation recorded when that reply began.

The model checks used by assistants are available to other front ends.
`design_tools::health` inspects solved sketches and tries releasing anchors
and Fix constraints in a copy. `validation::check` can change one length
in two independent replicas and rebuild. `dependencies` compares the
affected models, placement overrides and drawing dimensions. It checks
affected patterns and cuts at their own steps, before later features
can obscure missing copies or consumed tools. It keeps the evidence for
each failure separate from the compact diagnosis given to a caller. Only
for a Part the edit itself changes does the diagnosis carry what the model
says about a step. After the last operation `part_edit::without_effect`
compares the bodies before and after each new step
(`ModelCache::before_step`), so a batch can report one that does nothing.
The edit path refuses a new failure. A trial instead lists it and retains
the other sample. No temporary edit enters the original project log.

`design_tools::sketch_edit::image` prepares strokes in the committed
sketch's own plane. The desktop's `design/sketch_image.rs` maps them to
pixels and returns a PNG with the image center and scale. The solver
classifies the geometry. The application window and any open sketch
draft stay out of the image.

For exact measurements, `design_tools::inspection` walks committed placements
through the model cache. It transforms measurements into the root document's
frame. The worker keeps kernel objects local. The window retains bounded
selection evidence in `authority/scope/geometry.rs`, including the placement
path and the source state. Any page of the current snapshot can be read in
any order, and each pick is checked against its issued snapshot. A measurement resolves
the exact item again on the worker before calling the shared measuring code.

The integration tests in `desktop-mcp/tests` drive the executable and
the local transport. `cadara/tests/assistant_access.rs` exercises grants,
concurrent edits and the delivery boundary. `assistant_design.rs` checks
the actual Part, Assembly, Drawing, image and discussion results.
`assistant_inventory.rs` checks the four toolbar groups against the
catalog. `desktop-mcp/tests/desktop_client.py` drives the stdio helper
against a hidden desktop window with disposable projects.

## 4. Rules that hold everywhere

**Saved versus session.** Saved: the log (persistent and user transactions
of every module, documents, folders, attachment ids) in `project.log`,
attachments in `.library/attachments/`, open drafts in `draft.recovery`
(outside the compatibility promise), per user app settings in
`.library/state.json`, the user id of the install in `.library/user.json`
and the steps a running window builds in `.library/building/` (outside it
too). Per user document state (camera,
sections, shown steps, hidden parts) is `PersistentUserData`
(`crates/modeling-module/src/persistent_user_data.rs`,
`crates/assembly-module/src/user_data.rs`), saved through
`apply_user_state` and never undone. Session only: `SessionData` (drafts,
active sketch and tool, rollback, sub dialogs), the view state, every
workspace field, the model cache.

**The log only grows.** Every accepted edit, undo, redo, section and
visibility change, and every camera save on leaving a tab whose view
changed (`view_frame::save_view`, `crates/workspace-kit/src/view_frame.rs`),
appends an entry. Nothing compacts it. Autosave rewrites all of it, opening
replays all of it, while an ordinary edit replays only its own entry, and an
undo or redo outside a draft the entries from a snapshot below the one it
reaches (section 2).

**Undo.** Per data and per session: `apply_changes_in` scopes an entry to a
data, `undo_in` and `redo_in` cancel and restore this session's entries of
that data (`crates/project/src/lib.rs`), and write nothing when they reach
none. Changes to documents and folders are project scoped. Inside an open
draft, undo steps the draft's own checkpoints in session data, and Accept
makes the draft one log entry.
Cancel leaves the draft with its checkpoints in its tab's workspace
(`history::Cancelled` in `crates/workspace-kit`), and Undo reopens it
through the recovery file's `KeptDraft::reopen` while
`Project::history_mark` is unchanged.
Undo and Redo are log entries of the session that made them
(`LogPayload::Undo`, `Redo`), so a reopened project shows the undone state.
A loaded project has no session (`Project::from_bytes`), and undo looks only
at the current session's entries (`SessionHistory` in `lib.rs`), so undo
history starts empty after a reopen.

**Determinism of `apply`.** The file stores changes, not results, so
`DataSection::apply` must give the same state from the same args in every
later version (`crates/module/src/lib.rs`). Some `apply`s do real work: a
sketch change runs `Sketch::apply_change` with its cascades over patterns,
polygons and fillets, and `SetExpression` or deleting a parameter runs the
sketch solver and stores its result (`settle_plain_expressions`). From
modeling version 2 the writer stores what that solve settled on in the
change (`PersistentData::settled`, called where the app records a change
and at a draft's Accept), and replay applies it without solving
(`docs/specs/saved-format.md` section 13). Changes written before still
solve on every full replay. Solver output therefore belongs to the
format, as do the naming rules and the same domain merge of the walk.
Guarded by the baselines in `crates/cadara/tests/baselines.rs`,
`crates/cadara/tests/every_change.rs`,
`crates/project/tests/float_round_trip.rs` and the name tests listed in
`docs/specs/saved-format.md` section 11. Loading runs the migration steps
on the JSON before deserializing (`FORMAT_STEPS` in
`crates/project/src/migration.rs`, one so far, from format version 1 to 2, and
each module's `Module::migrate_args`, `migrate_user_args` and `migrate_draft`,
which no module needed yet), and
`check_versions` refuses newer or unknown files.
What replay computes takes `atan2`, `hypot`, `sin`, `cos` and `acos` from
the `libm` crate (`sketch_solver::math`, a `clippy.toml` in
`sketch-solver` and `modeling-module` refuses the `f64` methods), and the
solver adds its products unfused, so a solve or a cascade gives the same
bits natively and on the web. Replaying a change also ends after an amount
of work every device agrees on, counted in bytes, items or multiplications
and never in time or memory: `MAX_NESTING` and `MAX_REPLACED_TEXT`
(`crates/modeling-module/src/expression.rs`), `MAX_COPIES`
(`src/operation/sketch_pattern.rs`), `MAX_WORK` and `MAX_READS`
(`crates/sketch-solver`). A new `apply` whose work can grow faster than the
change that asks for it gets such a bound, and moving one raises the
module's version (`docs/specs/saved-format.md` section 11). `crates/replay-check` checks that the
baselines replay to the bits recorded natively, on every platform and on
the web, also with every solve stored.

**Thread safety.** Public types of `computegraph`, `project`, `storage`,
`model-cache`, `model-mesh`, `modeling-module`, `assembly-module`,
`drawing-module`, `materials`, `annotations`, `modeling-workspace`, `scene`,
`merge-review`, `sketch-solver`, `sync`, `view-lines`, `joining`, `connection`
(natively), `session` and `occara` are
`Send + Sync` and each crate has a `tests/thread_safety.rs`. Threads exist
only natively: the page
is single threaded and the worker has its own memory. OCCT shapes share
their topology, and meshing writes triangulations into it (onto edges by
appending to a shared list of curve representations, unverified in the OCCT
source). The
rule that keeps the native build safe is "triangulate once before
publishing, copy before writing", not a lock:

- A walk that goes past its reused prefix, or ends inside the walk cache's
  chain before its last link, deep copies every shape first
  (`WalkState::copy_shapes`, `Walking::resume`, `walk/cache.rs`), and
  imports deep copy the cached STEP solids (`walk/import.rs`).
- The running walk may write into the shapes of its own links until its
  result is triangulated, so no other walk reads them before: a walk beside
  it copies shapes of the published chain, or gets a copy the running walk
  made between two steps. A walk that takes the whole chain without a copy
  holds the chain's write lock while its result is meshed.
- A built model is triangulated at 0.01 before anyone can take it
  (`model_mesh::rich_mesh::triangulate`, called by the model cache in
  `build_data`, `crates/model-cache/src/lib.rs`, before the walk's steps
  replace the chain, on every thread that builds), once: a face the mesher leaves without triangles gets a
  triangulation without triangles (`Shape::triangulate`), like the slivers
  where two half turns of a coil meet, since meshing it again beside its
  meshed neighbours can loop in the kernel. No mesher run at that
  deflection or a coarser one meshes such a face again, also after the
  worker's transfer to the page. Later meshing at that
  deflection or a coarser one only reads,
  since `Shape::mesh_mapped` keeps a triangulation every face holds
  (`MeshCache::mesh`, whose lock serializes only itself). Thumbnails read
  that triangulation too (`Shape::triangulated`).
- Meshing at another deflection, or of a shape not triangulated yet, works
  on a deep copy: export (`Triangles::of`, `mesh_export.rs`) and thumbnails
  (`thumbnails::render_shape`, natively). Sketch regions mesh faces built
  fresh.
- The walk meshes a deep copy of the faces a Fillet or Chamfer made when
  the kernel's checks find its result invalid, and fails the step when one
  of them gets no triangles (`walk/edge_feature.rs`).
- The walk also meshes deep copies of the new faces of every boolean but a
  Coil's, to refuse a body the view can't draw whole (`Sound`,
  `walk.rs`, with `Shape::draw_whole`). A large face is meshed coarsely, and
  at 0.01 only when its coarse triangles don't cover it.
- A face center (`snap::face_center`, which the snap anchors of
  `model-mesh`, joint snap frames and face axes read) copies the face's
  topology without its geometry, so the copy shares the surface and the
  stored pcurves, and integrates a face that holds only the copy's outer
  loop (`Face::outer_centroid`). Building a face from the model's own loop
  runs `SameParameter` on its edges and rewrites their flags and tolerances,
  which a later walk resumed from the cache copies, and even adding that
  loop to a face freezes a wire a pipe left free. A deep copy of the loop
  alone drops the pcurves, which moves the center of a face whose edges are
  inexact.
- Interference compares deep copies of the two placed shapes on its own
  thread, since an OCCT boolean may write into its arguments, and
  triangulating the shared solid writes into the faces and edges it shares
  with the copies. It triangulates the solid before publishing it (`compare`,
  `crates/assembly-module/src/interference.rs`).

These operations of `occara` write into the faces and edges of a shape
they are given, seen by comparing `Shape::write_binary` before and after
each on five bodies: `triangulate` (and the meshing that calls it),
`unify_same_domain`, a boolean with a body that touches in a flush face,
`fillet`, `chamfer`, `shell`, `Face::extrude_op`, `Face::from_wires` and
`Compound::add` (one flag). The queries, the copies, `transform_op`,
`moved_op`, `remove_faces_op`, `offset_faces_op`, `offset_patch_op`,
`move_faces_op`, `thicken_op` (which offsets a copy of its faces) and a boolean that
crosses the body wrote nothing, and neither did `FaceDraft` on two bodies
(`crates/occara/tests/draft.rs`). Every caller
outside the walk hands the writing ones shapes no other thread holds yet,
except that `Compound::add` sets the same flag on shared ones. The code states the rule
at `unsafe impl Sync for Shape` (`crates/occara/src/shape.rs`).

A `fillet`, `chamfer` or `shell` that fails has written into the shape too,
which can decide whether the next one builds. So the walk takes the body's
`Shape::state` before it tries one, and `ShapeState::restore` puts back the
tolerances, flags, points and curves once it failed and after each build
that only looks for the reason (`walk/edge_feature.rs`, `walk/shell.rs`).
The retry of a step runs on the body as the first try left it, since saved
steps built that way. The state leaves the surfaces out: a Fillet or
Chamfer beside a loft's side can raise that surface's degree, which keeps
its form.

**Ending the process.** No thread may run in the kernel while the process
ends through `exit`, which a return from `main` calls too: it destroys the
kernel's type descriptors and thread pool, and a build that still uses them
crashes or never lets the process end. `background.rs` of `workspace-kit`
counts the threads that do kernel work, so a new one starts there or is
joined by the thread that starts it. The app ends with `background::exit`,
which skips that teardown while one runs, with `_exit` on unix and with
`TerminateProcess` on Windows, where `_exit` would still run the detach
code of DLLs, such as graphics drivers, after the other threads were ended
with whatever locks they held. A test process always
calls `exit`, so both harnesses wait for the count to reach zero when they
are dropped (`background::finish`), and a test with threads of its own
joins them, starts them with `background::spawn_kernel_work` and ends
with `background::exit`, as `crates/cadara/tests/stop.rs` does, or builds in
a child process it kills, as `crates/modules/tests/received_entries.rs` does.
`crates/workspace-kit/tests/exit.rs` ends processes this way while they
build. A process whose window can't go on ends with `background::fail`,
which always skips the teardown: libX11 calls `exit` itself when its
server goes away, so the app gives it a handler
(`background::fail_without_display`), and a run of the window that ends
with an error, as without usable graphics, doesn't panic. iced drops the
error of a lost Wayland server, so there the run ends like that of a
closed window, with `background::exit`. On macOS a logout, restart or
shutdown still ends the app through `exit` (`native_quit.rs`).

**Where background work may run.** Walks run only in the model cache's
background or remote builds. Natively the asking thread may wait up to
16 ms for a new build, or 100 ms for a first one. Model meshing runs as a background output natively.
Drawing must never build or wait (`NoBuildsHere`). The one walk outside the
cache is the debug driver's (`crates/part-workspace/src/debug.rs`,
`build_with`). Natively an export meshes and writes on a thread of
`background::spawn_kernel_work` (`crates/workspace-kit/src/export/job.rs`),
and an opened 3D print dialog reads its bodies on another (`export/print.rs`),
on the web between the frames of the page.
The changes History lists are read on a thread of it too, which only reads a
copy of the project (`history_mode/reading.rs`).
The click takes the model, whose shapes nothing changes once they are
published, and the thread only reads them: meshing and STEP both work on
copies. The dialog holds the running export (`Job`) for its first half second
and polls how it ended in the workspace's `catch_up`. Then the shell takes it
over (`KindWorkspace::take_export`, `crates/cadara/src/export_notice.rs`), as
it does at once from a workspace that goes, so an export never ends with its
tab. Dropping the `Job` stops it, only one is alive at a time, and
`background::exit` waits until a stopped one
removed its unfinished files. On the web each export has a worker of its
own (`crates/cadara/src/worker.rs`), which takes the solids as bytes, gives
the file back, which goes to the browser without passing through the page's
wasm memory, and ends with its `Job`. Everything else in
section 2's list runs on the UI thread.

**Requests from the view.** What the view asks of the app is a
`ViewRequest` in the view state's outbox
(`crates/modeling-workspace/src/viewport/outbox.rs`), never a field of
the view, the tools or the inbox. The view adds one with `Outbox::push` when
requests of its kind queue, or with `Outbox::replace` when only the latest
counts, and the app takes it where it acts on it, in its `refresh` after
every message (`Outbox::take`, `Outbox::withdraw`). A gesture that voids a
waiting request withdraws it, as a miss withdraws a waiting pick. Every
workspace that can produce a kind takes it, since a pushed kind nobody
takes grows with every gesture. Fields stay for state both sides read.

**Layers.** Only the UI crates `cadara`, `icara`, `viewport`, `workspace`,
`workspace-kit`, `part-workspace`, `assembly-workspace`, `drawing-workspace` and
`modeling-workspace` depend on an iced or wgpu crate (`iced_*`,
`wgpu-*`, `naga`, `winit`) or on a UI crate, also through dev, build or web
only dependencies, so tools and tests use every other crate without a
window. `ci/check-layers.sh` checks every other workspace crate, so a new
crate is checked from the start, and prints the path that brings a UI crate
in. A new front end, view or workspace crate joins its list of UI crates, which
also names `web-check`, whose tests run the app. `scene` sits
between them and the core: it is not a UI crate, and the same script fails
when a crate `scene` is made from (`model-mesh`, `modeling-module` and
what they use) depends on it, or when the overlay layer of the modeling
view and the surface stage under it name each other (section 7.5). Tests live
in each crate's `tests/` directory, and `ci/check-inline-tests.sh` fails on
a test in `src/`. Both run in `cargo make verify` and in CI.
`ci/check-web-clock.sh` runs clippy on the web build and refuses std's
clock, which panics in the browser. It needs the wasm toolchain, so it is a
task of its own (`cargo make check-web-clock`) and a step of the CI's wasm job.

**Errors.** `thiserror` enums per operation with sentence messages
(`format::DecodeError`, `saved::FromBytesError`, `ApplyError`,
`workspace::RestoreError`). Step failures are data, not `Result`s:
`StepError`, `StepWarning` and `StepNote` per step in `BuiltModel`
(`crates/modeling-module/src/step_error.rs`), shown in dialogs and the
Design tree. Kernel failures become `KernelError` or a logged `None`
(`occara::error::logged`). A panicking build is caught natively and
remembered as a failure, on wasm it aborts (section 3.5). File errors go
to the shell's banner through `Request::FileError`. `.expect()` messages
state the invariant they rely on.

## 5. Debts and odd spots, ranked

Ranked by how likely they bite a user and what they cost a maintainer.

1. **Work on the UI thread grows with the project.** (user-visible) The
   list in section 2. Measured without a window on projects of up to a year
   of work (`cargo bench -p cadara --features debug-driver --bench large`).
   The largest has 19 parts of up to 200 steps, an assembly of 300
   placements, branches and 50,000 log entries. Editing, saving, Undo and
   the drag of a sketch point take a few milliseconds there: a view shares
   its data with the replay it goes on from, and an entry costs what it
   changes. What replays or reads the whole log grows with its age. On a
   quiet desktop opening the project takes 0.5 s, the import of a branch
   0.25 s and the first switch to a branch 0.2 s, and two to three times
   that while other programs keep it busy. History shows after 0.15 to 0.35
   s on such a busy desktop and names all changes after 2 to 7 s. The
   reading runs beside the window, whose own thread spends 0.5 to 1.1 s of
   computing on it in pieces that name changes and take over what was read.
   The longest piece held the window for 0.1 to 0.4 s. On the web the
   reading takes its turns on the page. A frame of the assembly with its
   Parts panel took 17 ms on that desktop and 19 ms while a part is
   dragged, as the panel builds a row per placement in every frame, in view
   or not. The first save of an open project serializes the whole log, and
   on the web each build request serializes every changed data whole.
   Browsers, phones and drawing on the GPU are not measured. The fixed mesh
   deflection of 0.01 (`modeling_module::VIEW_DEFLECTION`) adds to it on
   large parts.
2. **The Part workspace is the largest and least tested part of the
   system.** (maintainer, regressions reach users) Few tests reach
   `crates/part-workspace`, through `WorkspaceHarness` (section
   3.9): the other tests of `crates/cadara/tests/` cover recovery, export
   and the baselines, those of `crates/storage/tests/` storage and
   autosave, and the crate exports only its workspace. `RefCell` caches
   let `view` write state (`src/lib.rs`). The inputs and switches of the
   steps are in tools with their own tests (sections 3.2 and 3.3).
3. **The project log grows forever.** (user-visible) Nothing compacts it
   (section 4). Opening and saving cost more the older a project is,
   whatever its size, and so does each import of a branch and each Undo of
   one. 50,000 entries take 1.6 MB on disk and 74 MB in memory, and reading
   the JSON takes about as long as replaying it (debt 1). `Project::history` is built whole, and each Undo or Redo of an
   Assembly edit or a document or data change replays the log again from
   the newest snapshot of its own line below the entry it reached. A
   timeline that follows the log as entries land needs to keep its light
   replay and shapes and extend them with entries `Replay::follow`
   accepts.
4. **The view state is written from both sides.** (maintainer)
   `ModelingViewportState` (`crates/modeling-workspace/src/viewport/state.rs`)
   is split into view, tools, inbox and outbox (section 3.7), but the
   parts are public fields that the app and the view both write (the
   selection, the sketch selection, the picked regions and curves). The
   shell and the shared workspace code reach into them (`refresh.rs`,
   `view_frame.rs`, `analysis.rs`, `box_select.rs`), and the renderer reads all four parts,
   the outbox through `model_refs`. The update node writes `view`, `tools`
   and `inbox` on every event, so every event copies those three parts
   once (section 3.7). Adding a feature that needs new state usually means
   a field in a part, a field in the workspace and a sync between them.
5. **Crash paths the bridge cannot catch.** (user-visible, rare) Release
   segfaults inside `Result` wrappers, but for reading STEP files, which the
   desktop app does in a child process (section 3.11), `expect`s in `occara` that turn
   caught errors into panics, the panicking `wasm-libc` stubs, and panics
   on wasm aborting the instance (section 3.11). `wasm-libc` itself is
   hand written libc with no tests of its own, and the web build runs on
   it.
6. **The compatibility promise has guards and a barely used migration path.**
   (maintainer, user-visible once broken) The baselines catch a change in
   how old projects build, and a change that must alter a stored change's
   meaning lands as a step in `FORMAT_STEPS` or a module's
   `Module::migrate_args`, `migrate_user_args` or `migrate_draft`, but the only
   step so far (`drop_branch_and_clock`) changes no entry. Solver output, naming rules and the same domain merge
   are all part of the format, so routine fixes there can hit this. Replay
   gives the same bits natively and on the web (section 4), while builds
   (the walk, regions) still use the platform's math library, so code that
   moves from a build into `apply` has to switch to `sketch_solver::math`.
7. **The memory of the walk cache.** (user-visible on parts of many hundred
   steps) Every link keeps a full walk state (`Link::after`), and the names
   of a step that changes any still take a table of their own, so memory
   grows with steps times model size (section 3.13). Keeping every fourth
   state would save about half of it, and an edit would walk up to three
   more steps, which on the baseline parts take up to 0.6 s each. A walk
   that resumes copies every shape, and the kept older builds of the part
   hold those copies: about 50 MB after an hour of edits in a plate of 200
   steps.
8. **Shape sharing is safe by a rule nothing checks.** (maintainer) The rule
   is "triangulate once before publishing, copy before writing"
   (section 4). A new path that meshes or edits a shared shape without
   a copy breaks it silently.
9. **Stop on the desktop cannot stop.** (user-visible, rare) A stopped
   build keeps running in the kernel until its call returns, keeping a core
   busy, and a call that never returns does so for the session. Stopping
   again stacks threads. The part's walk cache is dropped and rebuilt from
   scratch (`ModelCache::stop`), and quitting skips the teardown of
   the kernel while such threads live (`background::exit`, section 4).
10. **Duplicated mechanisms.** (maintainer) The view state keeps a copy of
    touch density for picking, handles and dimension spots
    (`Inbox::touch_density`), set from `icara::density` in `refresh.rs`
    `sync_touch`, since the viewport's nodes rerun only when their
    state changes. Typing into a value box keeps where it started and puts
    it back on Esc in one way per kind of number, each tied to its draft's
    undo (`NumberEdit` in `part-workspace`'s `value_box.rs`, `PatternEdit`
    in `sketch_patterns.rs`, `AssemblyWorkspace::typed_box`).
11. **The shell's structure.** (maintainer) Each kind registers once per
    side (`modules::kinds` for the model cache, `workspaces::kinds` for the
    shell, section 3.8), but shell files still name Part or Assembly where
    a feature belongs to one of them: inline parts (`explorer.rs`,
    `thumbnails.rs`), the title and its `New drawing` (`title.rs`), dropping a part into an assembly
    (`place_drop.rs`) and the debug driver's pointer events, sent to every
    tab as Part messages (`workspaces::event`). So do five files of
    `workspace-kit`, which names both modules: `export.rs`, `documents.rs`,
    `analysis.rs`, `analysis/interference.rs` and `analysis/section.rs`
    (`UserSections`). `KindWorkspace` lives in
    `workspace-kit` beside `LibraryState` and `PreviewGuards`, which its
    `shared` takes, while the files of the projects folder are in `storage`.
    And the project on screen lives in `App` fields, with
    another one swapped in from `open_projects` by `std::mem::replace`
    (`tabs.rs`, `activate_project`), so every shell path must know which
    set it reads (`project_io.rs` `rescan` handles both).
12. **Joints apply in order.** (product limit) `BuildState::join`
    (`crates/assembly-module/src/build.rs`) moves one group onto another per
    joint and solves only loops. Where every joint has `together`, a loop
    is solved with all its joints (`together.rs`, `mechanism.rs`), so the
    order matters only for which joint fails when they conflict. One joint
    without it keeps `joint_solver.rs`, whose result depends on the order,
    for saved assemblies. A failed joint leaves its part at its stored
    placement, which Accept and a drag store (`kept.rs`), with an error.
13. **Replay snapshots have no byte bound.** (user-visible on projects with
    large data) Only their count is bounded (section 3.13). On the largest
    project of the `large` bench the first view with its snapshots takes
    19 MB, 60 edits 5 MB more, and an hour of 240 edits leaves the memory of
    the app where it was, so this matters only for data of megabytes that
    changes often. A project pays for about 10 to 25 versions of the data it
    edits, and up to 513 copies of its data when every entry changes all of
    it. A byte budget is more than a few lines: data does not know its size,
    so a module would report it (a size function in the registry next to
    `init_data`, or the length of the serialized data, paid at every
    snapshot), each `Line` would add up the data a snapshot does not share
    with the one before it, and `Line::thin` would drop the farthest
    snapshots past the budget.
14. **Dead or interface only code.** (cosmetic) `Project::merge_branch`,
    which only tests call.
15. **Global state.** (cosmetic) `SELECTED` in `assembly-module` (an
    identity memo, section 3.4), the bound of the builds of visited points
    (`Copies::of_all_projects`), `transfer::label`'s
    `static LABELS`, which leaks each distinct
    label once (`crates/modeling-module/src/transfer.rs`), the raw pointer
    thread local `MODULE_REGISTRY` (`crates/project/src/module_data.rs`),
    `native_pinch::PINCHES`, the touch density statics of
    `icara::density`, the wake channel of
    `background.rs` in `workspace-kit`, the worker thread locals of `worker.rs`, the
    installed store of `storage::fs` and the mirror of `BrowserStore`, and the
    `static mut`s of `wasm-libc`.
16. **Large files.** (maintainer) Some files hold several concepts, such as
    `crates/part-workspace/src/selection.rs`, `crates/computegraph/src/lib.rs`,
    `operation/sketch_solve.rs`, `operation/sketch.rs` and
    `crates/occara/src/shape.rs`, and many functions carry a
    `too_many_lines` waiver.

## 6. Decisions

Decided on 2026-12-06.

- **View state.** `ModelingViewportState` is split after 0.1, starting with
  one typed outbox for what the view asks of the app, in place of new
  fields (debt 4). Split on 2026-12-15 into view, tools, inbox and outbox,
  shared by reference count (section 3.7).
- **Part workspace tests.** The Part workspace gets tests through a
  headless harness after 0.1 (debt 2).
- **Log growth.** After 0.1: replay snapshots (kept in memory, section
  3.13), an undo that does not replay the whole log, and saves that append
  instead of rewriting, under a new format version. Since 2026-12-22 a save
  compresses only new entries without a new format (section 2), which
  leaves writing and hashing the whole file, off the UI thread. The log is never
  compacted, since its history is a feature that time travel and
  multi-user editing build on (debts 1 and 3).
- **Shape thread safety.** The rule of section 4 gets written down on
  `Shape` and `BuiltModel` after 0.1. A walk ending inside the walk cache's
  chain already copies its shapes (`Walking::resume`), so no build writes
  into published shapes (debt 8).
- **Kernel bridge.** The declarations without `Result` stay. The work goes
  into null and range guards in the C++ wrappers, removing the `expect` on
  a `Result` call in `occara` (`Vertex::point`) and the panicking stubs of
  `wasm-libc` (debt 5).
- **Migration.** An additive change with a default stays the rule for
  simple changes and raises the module or format version without a
  migration step, and a change of meaning takes a migration. The
  migration pipeline (`FORMAT_STEPS` and the `Module::migrate_*` hooks,
  `docs/specs/saved-format.md` section 3) is built and holds one step, of the
  format (debt 6).
- **Stop on the desktop** is a known limit of 0.1 (debt 9).
- **After 0.1.** The rules for committing a sketch edit move into
  `modeling-module`, and the Part and Assembly workspaces move out of the `cadara` crate into crates of
  their own (debts 2 and 11).
- **Workspace dispatch** keeps the closed enum while there are two kinds
  (debt 11). Replaced by plan decision 8 (accepted 2026-12-13): one
  registration per kind on each side, with a test-only third kind
  (section 3.8).
- **`CLAUDE.md`.** Interaction behavior lives in `docs/specs/`, and
  `CLAUDE.md` keeps rules, commands and pointers.

## 7. Recipes

What to read and what to touch for each kind of change. A recipe names
the extension point, the files, the tests that fail when the change is done
wrong and the rules to check, and ends with its exercise: one test that
runs that kind of change end to end, in `cargo make verify` and so in CI.
It describes the code as it is: where a kind of change has no single
extension point yet, it lists every place the change reaches. A change
that moves what a recipe names updates the recipe in the same PR.

### Read this for that change

| Change | Read | Recipe |
|---|---|---|
| A bug fix | The area of section 3 that owns the code, the spec in `docs/specs/` | 7.1 |
| A new step kind of a Part | Sections 3.3 and 3.8, `docs/specs/steps.md`, `docs/specs/naming.md` | 7.2 |
| A new module with its document kind | Sections 3.1, 3.2, 3.5 and 3.8, `docs/specs/document-kinds.md`, `docs/specs/saved-format.md` | 7.3 |
| A new workspace | Sections 3.7, 3.8 and 3.9, `docs/specs/document-kinds.md` section 4 | 7.4 |
| A second renderer | Section 2 steps 6 and 7, sections 3.7 and 3.13 | 7.5 |
| A new front end | Sections 1, 2 and 3.5, "Where background work may run" in section 4 | 7.6 |
| An outside tool that reads and writes projects | Sections 3.1 to 3.4, "Saved versus session" in section 4, `docs/specs/saved-format.md` | 7.7 |
| A change to a saved type | "Determinism of `apply`" in section 4, `docs/specs/saved-format.md` sections 3 and 11, "Saved formats" in `CLAUDE.md` | Rules of 7.1 |
| A sketch or solver change | "Sketches and the solver" in section 3.3, `docs/specs/sketch.md`, `docs/specs/drag-constrain.md`, the drag tests `crates/modeling-module/tests/sketch_drag.rs`, `crates/modeling-workspace/tests/point_drag.rs` and `curve_drag.rs` | Rules of 7.1 |
| A kernel call | Section 3.11, "Thread safety" in section 4, "Working with OpenCASCADE" in `CLAUDE.md` | The `crates/occara` files of 7.2 |
| A text the user sees | `docs/specs/texts.md` | Rules of 7.1 |
| A build or cache change | Sections 3.5 and 3.13, `docs/specs/background-rebuild.md`, `docs/specs/pending-nodes.md` | Rules of 7.1 |

### 7.1 A bug fix

**Extension point.** None: the fix goes where the rule lives. Rules about
a part, a sketch or a build belong in `modeling-module`, `assembly-module`
or `model-cache`, those of Measure, of STL, 3MF, OBJ and DXF files, of flat patterns and of
STEP import in `model-io`,
and the app only shows their result, as it does for the
sketch commit rules (`sketch_commit.rs`, section 3.3).

**Reproduce first**, then fix:

- What the user sees: the debug driver (`docs/debug-driver.md`, "GUI
  Debugging" in `CLAUDE.md`), with steps in separate command files when
  timing matters.
- Part or Assembly workspace logic: a test on `WorkspaceHarness`
  (`crates/cadara/src/harness.rs`) in
  `crates/cadara/tests/part_workspace.rs` or `assembly_workspace.rs`
  (section 3.9).
- Building, naming and solving a part: `crates/modeling-module/tests/`,
  through `PersistentData::build` (`src/walk.rs`).
- Builds, stand-ins and Stop: `crates/model-cache/tests/` (`remote.rs` for
  the web worker's path, `held_models.rs` for what it leaves out). The start after a crash: `notes.rs` there and
  `crates/cadara/tests/after_a_crash.rs`, which kills one building process and
  has another abort in the middle of a build.
- The view and picking: `crates/modeling-workspace/tests/`, gestures:
  `crates/viewport/tests/gesture.rs`.
- The mesh, its names, the bytes the worker sends and the mesh cache:
  `crates/model-mesh/tests/`, with every baseline mesh in
  `crates/cadara/tests/baseline_meshes.rs`.
- STL, 3MF, OBJ and DXF files, flat patterns, Measure's quantities and STEP import:
  `crates/model-io/tests/`,
  with every baseline body in `crates/cadara/tests/baseline_exports.rs`.
- The lines of a view: `crates/view-lines/tests/`.
- Kernel calls: `crates/occara/tests/`.

**Tests.** A regression test in the `tests/` of the crate that owns the
rule. A fix that changes how a saved project builds or replays fails
`crates/cadara/tests/baselines.rs`, `crates/cadara/tests/every_change.rs`
or `crates/replay-check/tests/replay.rs`. Their records are written again
with `CADARA_RECORD=1` only with the reason in the commit message, since
it changes saved projects.

**Rules.**

- A fix the user sees updates the spec in `docs/specs/` that describes it.
- Solver output, naming rules and the same domain merge belong to the
  saved format (section 4): changing what a stored change means takes a
  migration (`docs/specs/saved-format.md` sections 3 and 11).
- A fix of the UI is checked with a debug driver screenshot.

**Exercise.** `an_add_apart_from_the_body_shows_an_info_line_in_its_dialog`
and `an_add_apart_from_the_body_shows_no_warning_in_its_dialog` in
`crates/cadara/tests/part_workspace.rs` pin a fix both ways through
`WorkspaceHarness`:
`cargo nextest run --all-features -p cadara --test suite_7 an_add_apart_from_the_body_shows_`.

### 7.2 A new step kind

**Extension point.** A variant of `ModelingOperation` and of
`ModelingChange` (`crates/modeling-module/src/operation.rs`), backed by a
module `src/operation/<kind>.rs` that implements `Operation`
(`apply_change`, `changes_to`). The compiler finds the matches on the
kinds, which name every kind instead of ending in a catch-all arm, so a new
kind is decided on in each of them: among others `ModelingChange::undo_name`,
`WalkState::apply`, `Operation::apply_change` and `changes_to` of
`ModelingOperation`, the questions in `dependencies.rs`, `WalkError::text`
and `lost_reference` in `step_error.rs`, `step_kind`, `step_icon` and
`takes`. The matches on a field or number together with a kind still end in a
catch-all arm: `Number::get` and `set`, `lost_picks.rs`, and
`PickField::label` and others in `selection.rs` and `selection/failed.rs` of
`crates/part-workspace/src`. The lists below mark what else the compiler does
not ask for. The Coil step (`operation/coil.rs`, `walk/coil.rs`) is the latest
complete example.

**Files in `crates/modeling-module/src`:**

- `operation.rs`: the variants, `ModelingChange::undo_name`,
  `ModelingChange::sets_same_field` (which folds repeated edits of one
  field into one change) and the `Operation` impl. Without the pair of the
  new kind in `apply_change` and `changes_to` no edit reaches the log, and
  `crates/cadara/tests/step_kinds.rs` fails.
- `operation/<kind>.rs`: the stored step, its change type and the undo
  names of its changes.
- `walk.rs` (`WalkState::apply` dispatches by kind) and `walk/<kind>.rs`:
  the build. A step with an add, subtract or intersect mode (Extrude,
  Revolve, Sweep, Loft, Coil, Contour flange, Gear) merges its tool through `merge_feature_tool`
  (`walk/extrude.rs`), with its `ProfileFeature` (`step_error.rs`), and a
  step that only adds material goes through `fuse_into_body` (section 3.3).
  Both take every body they touch. A step that keeps to one body, like Flange
  or Convert to sheet, names it to `fuse_into_solids` and `subtract_from_solids`.
- `dependencies.rs`: the steps and picks it references, and the error of
  a missing input. Not asked for: `every_piece` in `operation/numbered.rs`,
  for a step that numbers its edges like a Flange. Without it Looks right
  keeps one piece of a cut edge.
- `step_error.rs`: its errors.
- `number.rs` (`Input`): its numbers that take expressions (`fixed`). Not
  asked for: `get` and `set` of a new number. Without them its field shows no
  value and drops what is typed, and `crates/cadara/tests/step_kinds.rs` fails.
- `topo/name.rs` (`NameTag`): the names of the faces and edges it makes
  (`docs/specs/naming.md`).
- `fields.rs` (`each_number`: the numbers each change sets) and
  `describe.rs` (`field_name`: the label of each other setting,
  `change_text`: its value in words), from which a merge review lists what
  two branches set apart.
- `persistent_data.rs` (`Step::apply_edit`), only when a change must
  also adjust expressions or picks.
- `tool.rs`, not asked for: `StepTool::part_number`, without which a new body
  gets no number and `step_kinds.rs` fails, and `StepTool::seed_only_region`.
- `tool/<kind>.rs`: its `impl Kind` (section 3.3), with an enum of its
  inputs, or `Only` for one, and an enum of its switches, or `NoSwitch`.
  The compiler asks for `inputs`, `missing`, `hint`, `takes`, `clear` and
  `switch`. `takes` says which of `held` with `take`, `take_plane` and
  `take_axis` the kind has to write as well, and `start`,
  `size_to_first_pick` and `set_mode` are for the kinds they apply to. Then
  its line in the table of `tool/inputs.rs` and its hints in
  `texts/en/inputs.ftl`.
- `tests/step_tools/every_input.rs`: the compiler asks for the field each
  input and switch is kept in. Its form without picks joins `new_steps` in
  `waiting.rs`, its switches `switches`. The tests then fail until every
  input fills and empties its own field.

**Files in `crates/part-workspace/src/`:**

- `step_kind.rs` (`StepKind`, `step_kind`, `step_icon`), `toolbar.rs`
  (`CREATE_TOOLS`, `search_names`), `tool_fit.rs` (`takes`).
- `params.rs` (`new_step_operation`, `update_params` and its
  `DraftMessage`s), `switches.rs` (which switch a message sets),
  `draft.rs` (`add_draft_step`), `dialogs.rs` (`param_dialog`).
- `selection.rs`: the pick field of each input (`PickField::of`, which the
  compiler asks for) and how the view's picks become its references
  (`selection/read.rs`). Not asked for: `lost_picks.rs`, for a field that holds
  a list of picks (section 3.8). Without it a lost pick can't be picked again
  or removed on its own.
- `debug.rs` (`debug_part_message`), with its messages in
  `docs/debug-driver.md`.
- An icon in `crates/icara/icons/` and `Icon` (`crates/icara/src/icon.rs`).
- One to three drawings in `crates/icara/drawings/` and the text of its tip in
  `tool_help.rs` (`step_help`). The tools of a sketch have theirs in
  `sketch_help.rs`, those of the Assembly, the Drawing and the tools several
  workspaces share in the `tool_help.rs` of their crate.

**Files on the side of the assistants**, so a command makes the step too
(section 3.15). The compiler asks for most of them. What it does not ask for
is marked, and there a forgotten kind or command is refused:

- `crates/design-commands/src/part_edit.rs`: the command as a variant of
  `Edit`, its picks (`selections`) and whether it is open
  (`Action::exposure`). Not asked for: the check of its inputs beside the
  others of its group (`check_faces`, `check_form`, `check_sheet`, called
  from `check_step`). A number of its own that can be edited later joins
  `Field` there.
- `crates/design-tools/src/part_edit/`: not asked for, the planner that
  fills the step through `NewDraft` and its `impl Kind`, in the file of its
  group (`faces.rs`, `forms.rs`, `sheets.rs`, `solids.rs`), called from
  `plan_with` in `mod.rs`. Asked for: `shapes_bodies` in `outcome.rs`, whether
  the step is there to change bodies, and `needs_placement_check` in
  `placements.rs`, whether an edit has to check it again in each placement.
- `crates/design-tools/src/effects/part.rs`: its `StepKind`, and what the
  command may write (`effects`).
- `crates/cadara/src/assistants/authority/typed/`: `permissions.rs`
  (`proven`, how the window checks the command again), `steps.rs` (`added`,
  which forms of the step a command could have made, for History after a
  reopen) and `aliases.rs` (the kind of its output and of the names it
  takes). Not asked for: a kind that gets a part number joins the list in
  `modeling.rs` (`solid`).
- `crates/cadara/src/assistants/design/inspect.rs`: the name of its kind in
  what an assistant reads.
- `crates/desktop-mcp/catalog/part.json`: its row in the inventory and its
  line in the guide, and `docs/specs/mcp.md`.

Revert needs nothing for a new kind. `typed/later.rs` reads the steps a
later change names from how the log saves it.

**Files in `crates/occara`**, when the step needs a kernel call `occara`
lacks: the C++ wrapper in `cpp/` and `include/`, its declaration in
`src/ffi.rs` and the safe API in `src/shape.rs` or a file of its own, with
a test in `crates/occara/tests/`, under "Working with OpenCASCADE" in
`CLAUDE.md` (section 3.11).

**Tests.**

- `crates/modeling-module/tests/<kind>.rs`: the build, its errors, and its
  names after an edit and a rebuild.
- `crates/cadara/tests/every_change.rs` fails until its log holds a line
  using each new variant (`CADARA_RECORD=1` adds them, and numbers the
  lines of two branches after a merge conflict, as the test's comment says).
- `crates/modules/tests/review_entries.rs` then fails until a merge review
  can name, read and write what each of those lines sets. A change that sets
  no field goes on its list `NO_FIELD`, one whose value no words fit on
  `NO_WORDS`.
- A baseline project using the step in `crates/cadara/tests/data/baselines/`,
  listed in `crates/cadara/tests/baselines.rs`, with its replay record in
  `crates/replay-check/tests/data/replay/`, listed in
  `crates/replay-check/tests/replay.rs`.
- For its command: `crates/cadara/tests/steps_by_command/` compares it with
  the dialog, `crates/cadara/tests/assistant_command_effects/part.rs` runs it
  and smuggles other writes into its plan,
  `crates/desktop-mcp/tests/assistant_edit_schemas.rs` reads its schema, and
  `crates/desktop-mcp/tests/catalog_commands.rs` fails until it has a row.
- A test too slow for a debug build goes into the default filter of
  `.config/nextest.toml`.

**Rules.**

- Its spec `docs/specs/<kind>.md` comes first and joins the list "Where
  behaviour is specified" in `CLAUDE.md`. `docs/specs/steps.md` says what
  every dialog shares, and the kind joins its lists of step kinds where
  it belongs. `README.md` lists the steps.
- The new variants are additive, so older projects still read ("Saved
  formats" in `CLAUDE.md`). Once a project with the step is saved, its
  build and its names are part of the compatibility promise.
- `apply_change` is deterministic and infallible (section 4).
- The selection made before the tool seeds its inputs
  (`docs/specs/picking.md`).

**Exercise.**
`a_fillet_seeded_from_a_selected_edge_keeps_the_name_of_its_round_after_a_rebuild`
in `crates/cadara/tests/part_workspace.rs` takes a Fillet from the selected
edge to Accept, rebuilds it after an earlier step changes, and picks its
round by the same name:
`cargo nextest run --all-features -p cadara --test suite_7 a_fillet_seeded_from_a_selected_edge`.

### 7.3 A new module with its document kind

**Extension point.** The `Module` and `DataSection` traits
(`crates/module/src/lib.rs`), `DataReferences`
(`crates/project/src/references.rs`) when its data places other data, and
a `model_cache::Kind` (`crates/model-cache/src/kind.rs`) and a
`KindWorkspace` (`crates/workspace-kit/src/kinds.rs`, section 7.4).

**Files.**

- A new crate `crates/<name>-module` with the four sections and the
  `Module` impl ("Module Development" in `CLAUDE.md`,
  `crates/assembly-module` as the closest example). Its dialogs draft
  its item as a `module::draft::Draft` in its session data: the item
  implements `Drafted` and the draft uses the engine's serialized form
  (section 3.2), with no `saved_draft.rs` of its own.
- The crate in `members` and `[workspace.dependencies]` of the root
  `Cargo.toml` and in the `Cargo.toml` of each crate using it, as
  `drawing-module` is in `cadara`, `model-cache`, `modules` and
  `replay-check`, and in the crate table and dependency graph of
  section 1 and "Workspace Structure" in `CLAUDE.md`.
- `modules::registry` in `crates/modules/src/lib.rs` (`register`, or
  `register_references`, and `register_writes_state` with
  `register_remap` for a copy, `register_field_writes` and
  `register_edits_objects` for the review of a merge, where
  `crates/modules/tests/registry.rs` asks for each hook or a reason), which
  the app, `worker.rs`, `harness.rs` and
  the tests and benches that open projects of every kind use. Many
  other tests build a registry of their own for the one module they
  test.
- Its `model_cache::Kind` in `crates/model-cache/src/<name>.rs`, as
  `part.rs` and `assembly.rs` are, added to `modules::kinds`. What it builds
  beside the model goes into `Shown::with`, and `write` and
  `read_written` carry it to the page from the web worker.
- Its `Kind` in `workspaces::kinds` (section 7.4), which puts it into the
  New menus and the empty state of the Projects page and the recovery file.
- Files that name a kind for a feature of its own (debt 11), when the new
  kind takes part: the shell's `place_drop.rs`, and `export.rs` and
  `analysis/section.rs` (`UserSections`) of `workspace-kit`.

**Tests.**

- `crates/cadara/tests/every_change.rs` names each module (its registry,
  the module versions of its log, the state it records and the
  transactions it traces), so a new module adds itself there and gets
  lines of its own.
- A baseline project of the new kind for `crates/cadara/tests/baselines.rs`
  and `crates/replay-check/tests/replay.rs`.
- `crates/model-cache/tests/remote.rs` for the worker encoding, and
  `crates/cadara/tests/third_kind.rs` for how a kind runs through the app.
- A `tests/thread_safety.rs` in the new crate when its types cross threads.

**Rules.**

- A fresh UUID (`uuid!`), `version()`, and the migration hooks
  `migrate_args`, `migrate_user_args` and `migrate_draft` for later
  changes (section 3.1).
- `apply` is deterministic and infallible (section 4).
- An older app refuses a file using a module it does not know
  (`check_versions`).
- `docs/specs/document-kinds.md` describes the kind.

**Exercise.** `a_post_is_created_saved_reopened_and_thumbnailed` and
`a_post_built_in_a_worker_replica_lands_with_what_its_kind_built` in
`crates/cadara/tests/third_kind.rs` run a kind known only to the test
through the app and a Web Worker replica: `cargo nextest run --all-features -p cadara --test suite_9 a_post_`.

### 7.4 A new workspace

**Extension point.** The `Workspace` trait (`crates/workspace/src/lib.rs`)
with `Context`, `ViewContext` and `Request` (`context.rs`) and `Panels`,
`Dialog` and `History` (`panels.rs`), and `KindWorkspace`
(`crates/workspace-kit/src/kinds.rs`), through which the shell opens it and
makes its shared state (section 3.8).

**Files.**

- The workspace in a crate `crates/<name>-workspace` on `workspace-kit`,
  as `part-workspace`, `assembly-workspace` and `drawing-workspace` are,
  with the trait
  implemented in their `src/boundary.rs`, in `members` and
  `[workspace.dependencies]` of the root `Cargo.toml`, in the `Cargo.toml`
  of `cadara` with its `debug-driver` feature, among the UI crates of
  `ci/check-layers.sh`, and in the crate table and dependency graph of
  section 1 and "Workspace Structure" in `CLAUDE.md`.
- `crates/cadara/src/workspaces.rs`: its `Kind`
  (`Kind::of_workspace`) in `APP_KINDS`. Shell code sends it a message
  with `WorkspaceMessage::of::<W>`.
- The plugins `viewport_plugins` returns. `ModelingViewportPlugin`
  (`crates/modeling-workspace/src/viewport.rs`) serves the Part and the
  Assembly workspace, and a workspace using it takes every `ViewRequest` kind its tools
  produce ("Requests from the view" in section 4). A workspace that shows no
  model brings a plugin of its own, as `SheetPlugin` of `drawing-workspace`,
  and draws its thumbnail in `KindWorkspace::thumbnail`.
- `debug_message` and `debug_dump` for the debug driver, documented in
  `docs/debug-driver.md`.

**Tests.** `WorkspaceHarness::create` opens a document of any kind of the
`harness::Kinds` it is given, as `crates/cadara/tests/third_kind.rs` does.
What it draws is checked with the debug driver and screenshots. Logic that
needs no UI goes into its module crate and is tested there.

**Rules.**

- Controls come from `icara` and follow the look the app has today.
- Drafts are a `module::draft::Draft`, live in the module's `SessionData`
  and reach the recovery file through `kept_draft` and `restore_draft` in
  its serialized form (section 3.2).
- Requests to the shell go through `Context::request`.
- `Workspace::typed` lists every field and dialog whose text goes with the thing
  it is for, also one added later, so the text stays when another person deletes
  that thing (section 3.9, "Texts typed for something deleted").
- `docs/specs/document-kinds.md` section 4 describes the boundary.

**Exercise.** `two_post_tabs_share_their_state_and_keep_their_drafts` in
`crates/cadara/tests/third_kind.rs` runs two tabs of the test kind's
workspace through messages, a shortcut and draft recovery:
`cargo nextest run --all-features -p cadara --test suite_9 two_post_tabs`.

### 7.5 A second renderer

**Extension point.** A `scene::Scene` (`crates/scene`), which the
modeling view's `RenderNode` builds every frame and hands the renderer in
`RenderPrimitive::scene` (`crates/modeling-workspace/src/viewport/rendering.rs`).
A renderer draws every occurrence's source mesh (or its run of the world
mesh), each body in its slot of `Scene::materials`, clipped by
`Scene::clip` with caps, seen through `Scene::view` at its own aspect, and
starts accumulated work over when what it draws changes. `Scene::revision`
fingerprints the world mesh, materials, clip and view for that, but nothing
reads it yet: the tracer compares the world mesh id (`Geometry::id`), the
materials, the clip, the view and viewport and its own finish and studio,
which a `Scene` leaves out (`tracer.rs`, `tracer/rays.rs`). To keep modeling
working it writes a `scene::depth::DepthImage` of the visible surface by
the convention of `scene::depth`, which the overlay layer draws against.
In the modeling view a renderer implements `Surface`
(`viewport/rendering/surface.rs`) to draw. `Surface` has no update: each
renderer has its own, which `RenderPipeline::update` calls by name,
`Rasterizer::update` with the scene and the frame and `Tracer::update` also
with the rasterizer and the tab's `Appearance`. The tracer submits its
queue work there. `Surface::encode`
runs any extra passes on the drawing encoder. `Surface::draw` draws into
the pass the overlay layer draws in next, with the depth cleared to 1.
The contract in `Surface` specifies the color format, `Depth32Float`, one
sample, the viewport offset, the background and how close the depth must
come to the rasterizer's for tints and lines to show without speckles.
The tracer requests another frame with `appearance::refine` while it
needs one, and so does a reference image that decoded.
The tracer is built on the rasterizer, not beside it. The rasterizer
updates every frame, also while the tracer draws, and draws while the
tracer prepares or cannot trace the view. The tracer's visibility pass
uses the rasterizer's pipeline layout (`Rasterizer::visibility_pipeline`),
mesh buffers with their shading normals (`Rasterizer::draw_visible`) and
`FrontDepth` caps (through the rasterizer's `Surface::encode`), and one
module glued from `viewport/shader.wgsl`, `rendering/normals.wgsl`,
`rasterizer/faces.wgsl` and `tracer/visible.wgsl` (`tracer/passes.rs`). A change to those buffers or to
`FaceVertexOutput` therefore reaches the tracer. A further renderer is
another field of `RenderPipeline`, a choice in `Appearance` and a branch in
`RenderPipeline::update` and `render`.
The overlay layer reads of the surface stage that depth and, through the
view state's `Appearance`, the status the tracer writes there: in a traced
view with Edges and grid off it leaves out the model's ordinary edges and
the ground grid (`Appearance::show_guides`, `overlay_layer.rs`). Of the
scene it reads only `Scene::view`, `Scene::clip` and `Scene::materials`
(`OverlayInput`, `viewport/overlays.rs`), and the view state's camera for what a `View`
leaves out. The overlay layer lives outside `rendering`,
so Rust privacy keeps it from naming the rasterizer, `Surface` and their
buffers. `RenderPipeline` (`rendering.rs`) is the one place both meet, and
hands the overlay layer only an `OverlayInput`, the frame and the pass.
`ci/check-layers.sh` also fails when either renderer names the overlay
layer, or the code both share (`rendering/gpu.rs`, `viewport/shader.wgsl`)
names either side, which privacy cannot catch. It does not see the read of
the tracer's status, which goes through `appearance`. On screen the render output is still an `ErasedPrimitive`
(`crates/viewport/src/lib.rs`) that iced's shader widget prepares and draws
with wgpu (`ShaderPrimitive`).

**Files.**

- `crates/scene/src/lib.rs`: the contract (units, occurrence paths,
  bodies and materials, the revision), `geometry.rs`, `view.rs`,
  `clip.rs`, `depth.rs`, `material.rs`.
- `crates/viewport/src/pipeline.rs`: `SceneGraphBuilder`,
  `RenderNodePorts`, `DynamicViewportPlugin`, `add_dynamic_plugin`.
- `crates/modeling-workspace/src/viewport.rs` (`ModelingViewportPlugin`)
  and `viewport/scene_nodes.rs` (`ModelNode`, `MeshingNode`,
  `SceneGeometryNode`, `SceneMaterialsNode`, `RenderNode`): where the
  model, its mesh and its materials enter the frame and become a `Scene`.
- `crates/model-mesh/src/rich_mesh.rs` (`RichMesh`: triangles and
  polylines with their names and a body per vertex, `MeshData` of
  positions) and `mesh_cache.rs`: the mesh a renderer draws, with no
  renderer type in it. Today's renderer makes its `Vertex`es from the
  positions (`rendering::vertex_bytes`).
- `viewport/rendering.rs` (the frame), `viewport/rendering/surface.rs`
  (the stage a renderer implements and the contract of its pass),
  `viewport/rendering/rasterizer.rs` and `viewport/rendering/rasterizer/`
  (Modeling), `viewport/rendering/tracer.rs` and
  `viewport/rendering/tracer/` (Ray traced), `viewport/appearance.rs`
  (tab settings and frame requests), `viewport/overlay_layer.rs`,
  `viewport/overlay_layer/` and `viewport/overlays.rs` (the overlay layer),
  `viewport/rendering/gpu.rs` and `viewport/shader.wgsl` (what both stages
  share).

**Tests.** `crates/scene/tests/` reads scenes without iced: a sectioned
assembly with a repeated part and a hidden instance, a source mesh that
stays the same while its first instance moves or hides, a part placed at
three depths, an edge preview,
and overlays placed on stub and ray cast depth images (`clipping.rs`,
`occurrences.rs`, `overlay_depth.rs`, `revision.rs`).
`crates/cadara/tests/worker_source_meshes.rs` builds the Desk lamp in a
`Replica` and checks the page reads the source meshes and places the world
mesh a build on the page makes, bit for bit. `crates/viewport/tests/pipeline/` drives a `Viewport` with a test
primitive and no window (`common.rs`, `program.rs`).
`crates/modeling-workspace/tests/picking.rs` covers what a click hits,
`crates/cadara/tests/picks/` compares the picks through the index with
looking at every edge and triangle (`whole_mesh.rs`) on assemblies and a
part of the bundled example, and counts what one pick looks at,
`overlay_input.rs` builds the overlay layer's input from a view, planes
and content alone, so a field added to it fails to compile there, and
checks the highlights made from it. `bvh.rs` checks instance bounds,
triangle identity and reuse across moves. `ray_tracing.rs` draws offscreen
on a compute adapter and checks depth against hover, accumulation, clip
planes, shadows and the studio switch, and skips where no adapter
qualifies, which the `ci` test profile prints. `shaders.rs` parses and
validates every module the viewport hands to wgpu, glued as the app glues
it, with naga and no GPU: those every device builds without downlevel
capabilities, the tracer's with half packing, and the Metal ray query
module as the Metal backend does. It does not see errors of pipeline
creation (entry points, the shared layout), the translation to MSL, HLSL,
SPIR-V or the GLSL of WebGL 2, or the browser's own compiler on WebGPU.
Pictures are checked with the debug driver's `shot`.

**Rules.**

- Picking stays on the CPU against the `RichMesh` (section 3.7), the
  scene's world mesh. The depth a renderer writes for the overlays is of
  those triangles: a source mesh moved by its transform in `f32` lands
  within a few `f32` steps of them, which can pass the two depth steps
  face tints allow today (the `Surface` docs).
- A placed part's source mesh id and positions depend only on its built
  model, however deep in the assembly it sits, so a renderer keys its
  per mesh work on `SourceMesh::id`. A Part's id, and the world mesh's,
  stay while a build slower than a frame runs, and change when a model
  is meshed again.
- `scene` reads no UI crate, and nothing it is made from reads it
  (`ci/check-layers.sh`).
- The overlay layer and the surface stage do not name each other (Rust
  privacy one way, `ci/check-layers.sh` both ways).
- Drawing never builds or waits (`NoBuildsHere`, section 4).
- The web draws through WebGL 2 or WebGPU with the patched `wgpu-hal`
  ("Patched wgpu-hal" in `CLAUDE.md`).
- GPU buffers are one set per window, shared by all tabs (section 3.13).

**Exercise.** `a_renderer_reads_a_sectioned_assembly_from_its_source_meshes`
in `crates/scene/tests/clipping.rs` reads a sectioned assembly from a
`Scene` without iced: a part placed twice from one source mesh, each
triangle moved by its occurrence onto the world mesh, a hidden instance
left out and the triangles the clip keeps:
`cargo nextest run -p scene a_renderer_reads_a_sectioned_assembly`. The
edge preview and overlays on a depth image are in `overlay_depth.rs`.

### 7.6 A new front end

Run `cargo run -p design-tools --example plate` to build a plate in
memory and change its width. The [example](../crates/design-tools/examples/plate.rs)
checks the resulting volume without opening a window or connecting to MCP.
The [rectangle tests](../crates/design-tools/tests/rectangle.rs) cover
constraints and resizing.

Run `cargo run -p design-tools --example reducer` to build a hollow
[reducer](../crates/design-tools/examples/reducer.rs) in memory. Four
dimensioned circles define the outer loft and the loft that cuts the
bore. One inlet diameter controls both ends and keeps a 2 mm wall. The
example rejects a size that would close the outlet, then enlarges the
inlet from 60 to 80 mm. Its [test](../crates/design-tools/tests/reducer.rs)
checks the four sketches and compares the solid's volume with the
difference between the two frustums.

Construct an edit from `design_tools::commands`,
check its inputs and resolve references against earlier results in the same
document. Give the planner fresh IDs and the build for that project view.
Apply its transactions to a private copy and rebuild before planning the
next edit. The plan of an Assembly also lists writes to the parts modeled in
it (`Plan::parts`), which are applied together with its own.
`design_tools::effects::of` says at most what the edit may write, for each
data it reaches, and `effects::State` reads what a transaction does write, for a front end
that does not trust its planner alone. The front end owns access, stale view
checks, validation of the
finished model and recording the accepted changes in the project.

The sketch tool and the planner share the rectangle construction in
`modeling-module`. A front end can query sketch freedom there too. Interactive
selection, previews and dialog state still belong to the workspaces.
A new toolbar action needs an explicit command before other front ends
can use it.

For an Extrude or Revolve with selected regions, the desktop binds
each selection to a grant and snapshot. The batch planner tracks edited
Parts by data ID so an edit and its inverse cannot revive a pick.
`part_edit::plan_selected` checks the sketch work limit, matches the
resolved sketch against the build and validates all handles before
splitting the curves once for the selection. It uses `Profile::pick` and
`Sketch::region_picks` just as the viewport does. The project keeps the
resulting region references.
Handles stay in the app. At replay, `part_edit::check_region_picks`
derives the picks again from the sketch at the original edit to check
their boundaries, probe points and pattern links. A front end checks
the first build with `part_edit::check_profile_result` before proceeding.
Before reverting a batch, the desktop follows later formulas and the
steps that own picked faces and axes, including pending Redo entries.
A sketch rename alone leaves its regions unchanged.

The sketch planner creates a native polygon, tangent lines and arcs for
a slot, or a spline over existing fit points. These use the regular
sketch transactions and remain editable in the workspace.
`part_edit/profiles.rs` resolves the sketch inputs for patterns and
sweeps with the parameters of each affected placement. `check_budget`
also takes the files of the project, since it builds the Part up to a
growing pattern and an imported body counts there. The Sweep planner
checks the ordered path and counts the closed profile boundaries before
the kernel builds the solid. Call `part_edit::check_sweep_result` on
that build before a later step can hide a failure. The dependency
comparison calls `part_edit::check_sweep_profiles_for` on the completed
change, including single edits, parameter trials and Revert. It compares
the walked sections so it sees projections that moved with another step.
`dependencies/profiles.rs` checks the actual builds, including overridden
placements, for lost region picks, missed cuts and collapsed spline spans.
For a Sweep or a feature with selected regions, a surviving side or cap
can show that a cutter met the stock. When a later feature has removed
those faces, `profile_cuts.rs` can replay each disconnected region alone
at the original step.
For picks that follow a sketch pattern, `RegionLookup::followed_regions`
reports each missing boundary as well as the regions that still build.
The planner compares those boundaries across the edit. A second missing
hole can leave the step's warning unchanged. Reducing the pattern count
deliberately removes copies from the comparison.

Each fit point pair identifies one span. Repairing a span cannot mask a
new collapse elsewhere on the same curve.

The drawing workspace and the drawing planner call the same `DrawingTool`
(section 3.8) and measure models with `design_tools::layout`, which also
builds for the web. The planner adds the bounds of an outside caller: how many
sheets and views, points on the paper, a model built without failures, a place
clear of everything and no edit without effect. The synchronous commands
that project views from a model run on native targets. In the desktop app,
`assistants/design/drawing_pdf.rs` prepares the same page for PDF export
and sheet inspection. For a PNG, `sheet_image.rs` uses the drawing
workspace's stroke renderer and rasterizes the font outlines with
`tiny-skia`. The client receives the selected page without a screen capture
or a file handle. Each assistant request shares a projection budget across
views. The model cache counts mesh inputs before scheduling projection
work and checks the accumulated work between slices, including before
reserving space for the projected grid. The interactive workspace keeps
its own scheduling and cancellation behavior.

For a client of the open desktop app see section 3.15. Extend the MCP
tool schema and the window's typed request together. A new editor command
does not compile before it states its exposure in `design-commands`, its
effects in `design-tools/src/effects`, in `proven` of
`typed/permissions.rs` what the window has to compute again, and in
`typed/aliases.rs` which kind of thing it makes and which its names stand
for. A transaction no command wrote before also has to pass `permitted` in
`typed/permissions.rs`, or in `typed/explosions.rs` or `typed/views.rs`.
Revert has to take it back (`typed/restore.rs`, for a drawing
`typed/drawing.rs`), tell which later changes do not depend on it
(`part`, `assembly` and `drawing` in `typed/later.rs`, with `picks.rs`,
`links.rs` and `parameters.rs` for picks, placements and formulas) and check
what formulas read afterwards (`typed/reads.rs`). A later change that
`typed/later.rs` does not know counts as depending on the batch, so Revert is
refused.
`cadara/tests/assistant_command_effects.rs` runs each command once and
smuggles undeclared writes into its plan, and
`assistant_typed_access/undeclared.rs` sends one through the window.
Register the schema in `server/tools.rs`, update the area's actions and
guide, and record each limitation and its client test. Keep an explicit
gap for a desktop command until the whole operation is available.
Exercise it over stdio and against the real window with scratch projects
([debug driver](debug-driver.md)). Keep the helper independent of startup,
project storage and the debug driver.

**Extension point.** The tools of section 3.2 for the step dialogs, whose
inputs and switches are there for every kind of step, and for every edit of
an Assembly.
Below the UI, `project`, `module`,
`modeling-module`, `assembly-module`, `model-cache`, `model-io`,
`model-mesh`, `scene`, `storage`, `view-lines`, `sketch-solver` and `occara` depend on neither iced nor wgpu. Above them, the workspaces with
their dialogs, selection rules, tool fit, suggestions and Esc ladder live
in `crates/part-workspace` and `crates/assembly-workspace`, and the
`Workspace` trait takes iced types (`iced::Task`, `Key`).

**What a front end without iced can use.**

- Open and save: `Project::from_bytes` and `to_bytes` with the registry of
  `modules::registry`, and the project folders and archives of `storage::files`
  (section 7.7).
- Read: `Project::create_view` and `ProjectView::open_data_by_id`.
- Build: `ModelCache::new` builds on the asking thread,
  `ModelCache::in_background` builds away from it through a `Background`
  (`crates/model-cache/src/background.rs`, with `background.rs` of
  `workspace-kit` as the native one).
- Edit: transactions recorded on a `ChangeBuilder` and applied with
  `Project::apply_changes_in` (section 2 step 4). The sketch commit rules
  are functions of `crates/modeling-module/src/operation/sketch_commit.rs`,
  the tools of a sketch are in `crates/modeling-module/src/tool/sketch_*.rs`,
  and a draft is edited through `SessionChange`
  (`crates/modeling-module/src/session_data.rs`). `StepTool` and
  `ItemTool` give the changes a dialog writes (`tool::record` records
  them), with the inputs and switches of every kind of step and every edit of an Assembly
  (sections 3.3 and 3.4). A front end reads its own picks into references.
  `DrawingTool` gives every edit of a drawing (section 3.8).
- Meshing: `model_mesh::rich_mesh` (`rich_mesh`, `RichMesh`) and
  `model_mesh::mesh_cache::MeshCache`, attached to the model cache like
  the view does. `occara::shape::Shape::mesh_mapped` is the kernel call
  below them.
- Export and Measure: `model_io::mesh_export` (`Triangles`, `ShadedTriangles`,
  `stl`, `three_mf`, `obj`), `model_io::flat` and `model_io::dxf` for a flat
  face or a sketch, `view_lines` and `model_io::view` for a view,
  `model_io::flat::unfold` for a bent sheet, `occara::step::write` and
  `model_io::measure`.
- Import: `model_io::step_import::add_assembly` records a STEP file as an
  Assembly and its Parts, `add_document` as a
  new Part document whose Import step holds it as an attachment, and
  `step_import::replace::Plan` plans and records a new file for an Assembly.
- Draw and pick: a `scene::Scene` of `scene::Geometry::of` the mesh
  (section 7.5), picked against its world triangles and named by the
  mesh's `faces`. The view's own picking is in `modeling-workspace`, a UI
  crate, so a front end casts its own rays.

**Tests.** `crates/modeling-module/tests/extrude_tool.rs`,
`crates/modeling-module/tests/step_tools/` and
`crates/assembly-module/tests/joint_tool.rs` drive the tools without a UI,
`crates/cadara/tests/steps_by_command.rs` compares the steps of the dialogs
with those of the assistant commands,
`crates/drawing-module/tests/tool.rs` drives every edit of a drawing, and
`crates/cadara/tests/drawing_edits_agree.rs` compares what the Drawing
workspace and the commands of assistants write for the same edit,
and `crates/modules/tests/front_end.rs` drives Extrude from a face picked
in a `Scene` with no UI crate in its dependencies.
`crates/cadara/tests/baselines.rs` opens projects and builds
them through `ModelCache` without a window, and
`crates/model-io/tests/headless.rs` opens, builds and exports one with no
UI crate in its dependencies, and `crates/model-io/tests/step_import.rs`
imports a STEP file and builds it the same way, also on the web. `WorkspaceHarness` runs the Part
and the Assembly workspace without one.

**Rules.**

- Drawing never builds or waits (`NoBuildsHere`, section 4).
- A built model is triangulated once before it is shared (section 4
  "Thread safety"). The model cache does it for every model it builds,
  `ModelCache::new` included, so only a model built outside the cache
  (`PersistentData::build`) must be triangulated by its caller before it
  is meshed on several threads.

**Exercise.** `a_face_picked_in_the_scene_is_pulled_up_accepted_and_undone`
in `crates/modules/tests/front_end.rs` picks a face in the scene on the
CPU and pulls it up through `StepTool`, with a refusal, Cancel, the
preview, Undo inside the draft, Accept and Undo:
`cargo nextest run -p modules a_face_picked_in_the_scene`.

### 7.7 An outside tool that reads and writes projects

**Extension point.** The saved format (`crates/project/src/format.rs`,
`saved.rs`) and the project folder (`docs/specs/saved-format.md`
section 1). A tool takes the registry from `modules::registry`
(`crates/modules/src/lib.rs`). The folder and archive helpers are in the
`storage` crate, which has no UI crate in its dependencies. A tool that edits
a part or an assembly the way a dialog does drives `StepTool` or
`ItemTool` (sections 3.3 and 3.4) and records their `Writes` with
`tool::record` on one `ChangeBuilder`.

**Files.**

- `crates/project/src/saved.rs` (`Project::to_bytes`, `from_bytes`),
  `format.rs` (`FORMAT_VERSION`), `migration.rs` (`FORMAT_STEPS`).
- `crates/storage/src/files.rs`: `deserialize_project`, `write_project`
  (atomic natively), `archive_project` and `unarchive_project` for
  `.hinagata` files.
- `crates/storage/src/layout.rs`: `PROJECT_LOG`, `RECOVERY`,
  `attachments_dir`.
- `Project::add_attachment`, `insert_attachment` and `attachments`
  (`crates/project/src/lib.rs`).

**Tests.** `crates/storage/tests/persistence.rs` and
`crates/cadara/tests/library.rs` read and write projects,
`crates/storage/tests/headless.rs` exports a project folder as `.hinagata`,
opens it, builds it and exports STL without a UI crate, and
`crates/cadara/tests/baselines.rs` opens `.cadara` files and builds them.
The tool of `crates/modules/tests/common/outside_tool.rs`
reads and writes the `.hinagata` zip itself, as a tool without the `storage`
crate does. `crates/modeling-module/tests/extrude_tool.rs` and
`crates/assembly-module/tests/joint_tool.rs` edit a project through the
tools.

**Rules.**

- Only `project.log` and the attachments fall under the compatibility
  promise. `draft.recovery`, `card.cache` and `.library/state.json` do not ("Saved
  versus session" in section 4).
- A tool writes changes as transactions through a `ChangeBuilder`, never
  as edited JSON, so every replay gives the same state.
- A tool that makes a new step without `StepTool` sets
  `Create::joins_touching`, else the step builds like one saved before it.
- Nothing locks a project. The app keeps an open project's log in memory
  and autosave rewrites the whole file (`Autosave`, `Save`), but
  only over the log it read or wrote, and joins one another writer stored
  in between. A tool writing a project the app has open still loses its
  changes when it writes blindly over a log the app just stored.
- A file with a newer format version is refused (`decode_with_version`
  in `crates/project/src/format.rs`), and one with a newer module version
  or an unknown module too (`ModuleRegistry::check_versions`), so a tool
  built against an older CADara cannot open newer projects.
- Attachments are named by the BLAKE3 hash of their bytes and stored
  deflated in `.library/attachments/` of the projects root. What
  `.library/reads/` holds is a cache a tool can leave alone.

**Exercise.**
`an_archive_edited_and_saved_as_a_copy_keeps_its_attachment_history_and_picks`
in `crates/modules/tests/outside_tool.rs` opens an archive holding a STEP
attachment with no UI crate in its dependencies, deepens an Extrude
through `StepTool` and saves a copy, and
`a_copy_an_outside_tool_saved_opens_in_the_app_with_its_history_and_picks`
in `crates/cadara/tests/outside_tool.rs` opens that copy of an archive the
app exported in `WorkspaceHarness`, with the same archive files, the log,
the new depth and a chamfer pick that only lands on the deepened part:
`cargo nextest run -p modules -p cadara outside_tool`.
