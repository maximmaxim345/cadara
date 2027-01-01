# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

CADara is an early-stage parametric CAD application built with Rust, OpenCASCADE, iced, and wgpu. It runs natively and in the browser. The project uses a modular architecture with:

- **Projects**: Containers for documents with version control
- **Documents**: Collections of data, with a primary data whose module sets the document's kind (Part, Assembly, Drawing)
- **Data**: Described by modules, defining their structure and operations
- **Modules**: Define data structures and operations (see `module` trait)
- **Workspaces**: Used to "open" and work with data, providing associated tools (for modifying data) and viewport plugins (for UI/visualization)

What the app does for the user is specified in `docs/specs/` (see "Where behaviour is specified" below). When implementing features, verify against the actual code in `crates/`, not design documents.

## Build System & Commands

CADara uses `cargo-make` as its primary build tool. All commands should be run from the repository root.

**Run frequently:** `cargo make verify`

Run this after making major changes and always before committing. It runs tests, linting, docs, formatting, spell-check, and dependency checks. Catching issues early saves time.

**For comprehensive verification:** `cargo make verify-all`

Includes everything in `verify` plus slower tests (e.g., comparing Rust vs C++ make_bottle implementations). Use before major commits or when changing core functionality.

### Essential Commands

```bash
# Once per checkout, and again after ci/occt-prebuilt.sha256 or crates/opencascade-sys changes
cargo make setup              # Use a prebuilt OpenCASCADE instead of compiling it
# Individual verification tasks
cargo make run-tests          # Run tests with nextest
cargo make lint               # Run clippy with -D warnings
cargo make docs               # Generate docs with warnings as errors
cargo make spell-check        # Run typos checker
# Single tests
cargo nextest run --all-features -p <crate-name> <test-name>
cargo nextest run --all-features -p computegraph test_basic_node
# Native development
cargo run -p cadara --all-features  # Run the main application (opens GUI window)
cargo build --release         # Build release version
# WASM development
cargo make dev                # Build WASM (dev) and start server on :8080
cargo make debug              # Build WASM with debug info and serve
cargo make build-wasm-dev     # Build WASM target only (development)
cargo make test-wasm          # Run WASM-specific tests
cargo make check-web-clock    # Refuse std's clock in web code, where it panics
cargo make bundle-web         # Build the release web app as one HTML file in target/web-bundle
```

Tests run in both native and WASM contexts. Only run `cargo make test-wasm` if specifically requested or when working on WASM-related changes.

## GUI Debugging: Drive the Real App

The app has a built-in automation driver so agents can verify GUI behavior
without OS-level screen recording or accessibility permissions. This is the
required way to verify UI changes: launch the app, drive it, screenshot it,
and **look at the screenshot**.

Native builds with debug assertions compile the driver. Use
`cargo build -p cadara --all-features` locally so Cargo can reuse the driver
dependencies in `cargo make verify`. The web and default release builds omit
the driver. `--features debug-driver` adds it to a native release build
for measuring (`cargo build --release -p cadara --features debug-driver`).

Launch with `CADARA_DEBUG_DRIVER=<path>` pointing at a command file the app
reads and deletes every 20 ms tick. Always set `CADARA_PROJECTS_DIR` to a
scratch folder so debug sessions never write into the user's `~/Hinagata` or `~/CADara`, and
`CADARA_BACKGROUND=1` to keep the window hidden, so the app never takes focus
from the user (`shot` still captures real pixels). Write each command file
atomically (write a temp file, then `mv` it onto the command path).

```bash
S=/tmp/cadara-debug
mkdir -p "$S/projects"
cargo build -p cadara --all-features
CADARA_DEBUG_DRIVER="$S/cmds" CADARA_PROJECTS_DIR="$S/projects" CADARA_BACKGROUND=1 ./target/debug/hinagata &
sleep 4
printf 'msg newproject:Personal\nmsg newdoc\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'shot %s/shot.raw\n' "$S" > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
```

The command lines (mouse, `ui*` widget input, keys, touch, `shot`, `dump`,
`meshdump`, `msg NAME`), a longer session, how to turn a raw shot into a PNG
and every `msg` name by area are in `docs/debug-driver.md`.

### Lessons that cost real debugging time

- **Batching hides timing bugs.** Commands in one file apply within one tick.
  A human clicks across many frames. To reproduce user-reported bugs, split
  steps into separate command files with `sleep` between them (this is how the
  camera-not-realigning-on-plane-change bug reproduced).
- **Synthetic clicks are pixel-perfect; real ones are not.** Touchpad clicks
  wiggle 1-3 px between press and release. Add jitter (`press`, `move x+2 y+1`,
  `release`) when verifying click handling. The viewport treats sub-4 px travel
  as a click, more as a camera drag.
- A blank or unchanged screenshot is a finding, not a failure to test. Compare
  against what the change should look like.
- Stop the instance you started by its pid (`kill $PID` of the launch), not
  by name, since another session may run its own instance.
- A model build that takes longer than a frame runs on its own thread, on
  the web every build in a Web Worker (`crates/cadara/src/builds.rs`,
  `crates/cadara/src/worker.rs`, `docs/specs/background-rebuild.md`) while
  the view keeps the model it showed, and keeps the mesh it drew while the
  mesh of a landed model is made (`docs/specs/pending-nodes.md`). `shot`, `dump` and `meshdump` wait
  for the builds the lines before them start to land and for the tab to
  draw their mesh, also in the same command file (at most 5 s,
  `docs/debug-driver.md`).

## Architecture

A fuller description of how the crates fit together is in `docs/architecture.md`.
`docs/architecture.md` describes the structure, flows, rules and debts of the code, not its sizes. A change that moves a responsibility, adds a crate, a cache or a flow between components, or settles one of its debts updates it in the same PR.

Before a change, read its recipe in `docs/architecture.md` section 7 (extension point, files, tests, rules and the exercise that runs that kind of change end to end), which starts with a "read this for that change" table:
- A bug fix: section 7.1
- A new step kind of a Part: section 7.2
- A new module with its document kind: section 7.3
- A new workspace: section 7.4
- A second renderer: section 7.5
- A new front end: section 7.6
- An outside tool that reads and writes projects: section 7.7

### Workspace Structure

The project is organized as a Cargo workspace with the following key crates:

- **`cadara`**: Main iced application, integrates all components, runs update loop. The shell (window, Projects page, tabs, header and history group, title box, the autosave loop, thumbnails, import, debug driver) lives in `crates/cadara/src/*.rs`, and `crates/cadara/src/workspaces.rs` lists the kinds of document the app opens and dispatches to the workspace of a tab
- **`workspace-kit`**: What the shell and the workspaces share: the kinds of document and what the shell lends a workspace (`src/kinds.rs`), the settings of the projects folder and reopening the drafts of its recovery file (`src/ui/`), background work, Section, Measure and Interference (`src/analysis.rs`), export, the pick list, the free part of the view, value boxes, the Parameters panel and undo notices
- **`part-workspace`**: The Part workspace, modeling one design with sketches, steps, the Design tree and the Parts and Parameters panels
- **`assembly-workspace`**: The Assembly workspace, inserting, moving and joining parts, with the Parts, Joints and Parameters panels
- **`drawing-workspace`**: The Drawing workspace, views of parts and assemblies on a sheet of paper with its own view of the sheet, the Sheets panel and the dialogs for views, dimensions, notes, paper and the title block
- **`opencascade-sys`**: Low-level FFI bindings to OpenCASCADE C++ library
- **`occara`**: High-level safe Rust API wrapping OpenCASCADE for B-Rep operations
  - `geom` module: Points, Vectors, Directions, Surfaces, Curves
  - `shape` module: Edges, Wires, Faces, Solids, boolean operations (fuse, fillet, extrude, shell, etc.)
- **`computegraph`** (with `computegraph_macros`): Core computation DAG framework with caching (powers viewport)
- **`viewport`**: Rendering and scene graph system using plugins and compute graphs
- **`module`**: Module system trait definitions for document data sections and transactions
- **`project`**: Project, document, and data management with change tracking and undo/redo
- **`workspace`**: The `Workspace` trait between the shell and a workspace, with its `Context`, `ViewContext`, `Request`, `Panels`, `History` and `Embedding`
- **`modeling-module`**: Concrete module implementation for parametric modeling features
- **`annotations`**: The module of a document's comments, data beside its primary data at an id fixed by the document: threads pinned to a face, an edge, a placed part or the whole document, and `PartPins` and `AssemblyPins`, which look a pin up in the finished part and on the parts an assembly places
- **`assembly-module`**: The module of Assembly documents: placed instances of parts and assemblies held together by joints
- **`materials`**: The Materials module: one material library per project, a data without a document at an id fixed by the project's root, and the built in materials a project copies on first use, without a UI crate
- **`render-setup`**: The module of a document's render setup, data beside its primary data at an id fixed by the document: the named views, `SavedView` (the camera convention) and the `ViewKind` trait through which a kind's module writes and recalls what a view shows
- **`drawing-module`**: The module of Drawing documents: sheets of paper with views of parts and assemblies, dimensions and notes. Saved data only
- **`merge-review`**: What the review of a merge or of a branch lists (competing fields, changes without effect, what fails in the result alone), grouped by document and worded, without a UI crate
- **`model-cache`**: The built parts and assemblies of one project, shared by every tab, instance, thumbnail and export that shows them
- **`scene`**: What a renderer draws of a shown model, without a UI crate: source meshes, occurrences with stable paths and transforms, a material slot per body, clip planes, the view and a revision, plus the depth convention the overlays draw against. The rasterizer draws from it, and a second renderer reads the same `Scene`
- **`model-io`**: STL, 3MF and OBJ export of solids, DXF export of flat faces, sketches and views, the reading of DXF drawings, the quantities Measure shows and the document a STEP file imports as (`step_import::add_document`), without a UI crate
- **`storage`**: The projects root and its project folders on disk and in the browser's IndexedDB: the folder layout, file access, project logs, autosave, `.hinagata` archives and the recovery file, without a UI crate
- **`sync`**: What peers of one project send each other over a transport the caller lends: the version handshake, summaries, entries, attachments by hash and unsaved values, without a transport or a UI crate (`docs/specs/sync.md`)
- **`model-mesh`**: The mesh of a built model with its faces and edges named for picking, and the mesh cache, without a UI crate. The model cache triangulates every model it builds before publishing it
- **`project-info`**: What a project says about itself (its description and tags), one data of its own module that belongs to no document
- **`view-lines`**: The visible and hidden lines of solids seen from a direction, worked out from their triangles in slices, without a UI crate
- **`modules`**: `modules::registry()`, the module registry with every module a project may hold data of. The app, its web worker and the tests that need both modules call it, and a new document kind registers here. `model-cache` does not depend on it
- **`modeling-workspace`**: The modeling viewport plugin (rendering, picking, camera, manipulators) the Part workspace draws with
- **`icara`**: Widget library and design language of the UI (light paper theme, outlined floating panels, serif headings, pill/tab/segment buttons). New UI goes through `icara` styles, not ad-hoc iced styling
- **`sketch-solver`**: Levenberg-Marquardt constraint solver for 2D sketches
- **`sketch-text`**: The outlines of letters in the four built in fonts and in font files, without a UI crate. `icara` takes its semibold fonts from it
- **`shots`**: `cargo make shots`, which turns debug driver shots into PNG files, compares two sets of shots and runs a driver script that takes a set (`docs/debug-driver.md`, Picture comparison)
- **`replay-check`**: Tests only, the baseline projects replay to the saved data recorded natively, each floating point number within 1e-6 of its size (within 1e-6 below a size of 1) and everything else exactly, and a printable screw fits its nut, on every platform and on the web (`cargo make test-wasm`)
- **`web-check`**: Tests only, the shell of the app runs in a browser (`cargo make test-wasm`, skipped without `chromedriver` in `PATH`)
- **`design-commands`**: The edits an assistant can ask for (`part_edit`, `sketch_edit`, `assembly_edit`, `drawing_edit`, `batch`), as typed commands with the checks of their inputs, whether each is open and optional JSON schemas, without a UI crate
- **`design-tools`**: Plans those commands as the transactions the dialogs write (`part_edit`, `sketch_edit`, `assembly_edit`, `drawing_edit`), declares what each may write (`effects`), reads models for assistants (`inspection`) and lays out drawings for the Drawing workspace (`layout`), without a UI crate
- **`desktop-mcp`**: `hinagata-mcp`, the helper an assistant starts over stdio: the MCP tools, their catalog and guides (`catalog/`) and the local transport to the open app, whose side is `crates/cadara/src/assistants` (`docs/specs/mcp.md`), without a UI crate or the kernel
- **`signaling`**: The service that introduces two devices of a session to each other, `cadara-signaling`: its messages (also for the web), what it does with them without a network or a clock (`Rooms`) and the service over `WebSocket` with a STUN responder, without a UI crate (`docs/signaling.md`)
- **`joining`**: How a guest proves itself to the host of a session and comes back, without a network, a clock or a UI crate, also for the web: the code, the steps of both sides (`Host`, `Guest`) and all the cryptography in one module (`src/proof.rs`)
- **`connection`**: Connects the devices of a session, without a UI crate: to signaling services, and through them directly to each other over `WebRTC` (`Connection`, a `Transport` of `sync`), natively on a thread of its own (`src/native.rs`), on the web through the browser (`src/web.rs`, tested in headless Chrome by `cargo make test-wasm`). `Hosting` and `Visiting` run the steps of `joining` over it, and natively `Nearby` and `Search` let them find each other on the local network
- **`session`**: The live session of one project, without a UI crate, also for the web: who hosts it (`HostSession`) and who takes part (`GuestSession`), over `connection`, `joining` and `sync`, and the file with its secrets each side keeps in the project folder. The app runs them in `crates/cadara/src/sessions.rs`, so far only for the debug driver
- **`texts`** (with `texts_macros` and `text-catalog`): The texts the user sees, one catalog per language in `texts/<language>/<area>.ftl`, as functions made while compiling, and the language in use
- **`wasm-libc`**: The libc and libc++ functions `wasm32-unknown-unknown-libcxx` leaves to the wasm build

### Core Architectural Concepts

#### ComputeGraph System

The `computegraph` crate provides a DAG-based computation framework that executes nodes in dependency order, caches intermediate results, rebuilds the graph each frame (viewport use case) and supports typed and untyped node connections. Custom nodes are defined using the `#[node]` macro.

#### Viewport Pipeline

The viewport uses a plugin-based architecture where **plugins are themselves ComputeGraph nodes**, added by workspaces. Each plugin builds a scene graph (also a `ComputeGraph`) of model nodes (build geometry from project data), operation nodes (e.g. meshing), render nodes (connected to render ports) and update nodes (handle input events, connected to update ports). The final scene graph is executed each frame with automatic caching. Example: `ModelingViewportPlugin` creates nodes for model → meshing → rendering pipeline.

#### Module System

Modules define document data and how it can be modified:
- **Data Sections**: Four types implementing `DataSection` trait:
  - `PersistentData`: Saved to disk, tracked in undo/redo
  - `PersistentUserData`: User-specific and saved, not tracked in undo/redo: the app writes it with `Context::commit_user_state` (`Project::apply_user_state`), outside every undo history like the camera (sections, shown and hidden steps and parts, `docs/specs/saved-format.md` section 6)
  - `SessionData`: Temporary, not saved, not tracked (per-session state)
  - `SharedData`: Temporary, not saved, not tracked (synchronized between users)
- **Transactions**: Each `DataSection` defines an `Args` type and deterministic `apply(&mut self, args)` method
- Modules have unique UUIDs and are registered in `ModuleRegistry`
- Example: `ModelingModule` stores parametric modeling operations in `PersistentData`

#### Workspace System

Workspaces define how users interact with data in the application
(`docs/specs/document-kinds.md` section 4):
- **Tabs**: a tab is a document, the data it edits and the workspace of that
  data's module (`Tab` in `crates/cadara/src/tabs.rs`, `WorkspaceState` in
  `crates/workspace-kit/src/kinds.rs`)
- **Boundary**: the `Workspace` trait (`crates/workspace`) gives the shell the
  workspace's viewport plugins, toolbar groups, history group, panels (the
  open dialog in `Panels::dialog`, which the shell places by size class),
  messages, shortcuts, Esc ladder, undo, drafts for the recovery file and
  debug driver messages and dumps
- **Context**: each call gets a `Context` (write access to the project, view
  and viewport, plus `Shared`, the state all tabs of the workspace share) or
  a `ViewContext` to read them while drawing. Both carry the shell's
  `workspace::Layout`, where the floating panels and the dialog lie. Requests to the shell (a file
  error, missing thumbnails, opening a tab) go through `Context::request`
- Example: `PartWorkspace` (`crates/part-workspace/src/lib.rs`) models a part with
  sketches, steps, the Design tree and the Parts and Parameters panels

#### Project System

The `project` crate keeps the complete change history of a project in a chronological log. A `ProjectView` is a read-only snapshot made by replaying the log, a `ChangeBuilder` records an atomic change set, and the workflow is: create `ProjectView` → make changes via `ChangeBuilder` → apply to `Project` → create new view. Documents hold data, one of them the primary data whose module is the document's kind. Every change is logged with its user and session, branches and checkpoints are partly implemented, and the design aims at multi-user collaboration with offline support.

#### occara (OpenCASCADE Bindings)

A C++ wrapper layer (a parse-able subset of C++) for performance-critical code, Rust bindings generated via `cxx`, and a safe, idiomatic Rust API on top, with WASM support through a specialized build configuration.

### Important Build Details

**OpenCASCADE fork:**
- `opencascade-sys` builds OpenCASCADE 8.0.2 from the
  `maximmaxim345/cadara-occt` fork at the commit in
  `crates/occara/occt_commit_hash.lock`, on branch `cadara/8.0.2` (V8_0_2
  plus CADara's commits for `wasm32-unknown-unknown` and kernel fixes).
  Older CADara commits pin commits on older fork branches, so those
  branches are never rewritten

**Static MSVC runtime on Windows:**
- `.cargo/config.toml` turns on `crt-static` for Windows MSVC targets, so
  the app links the C and C++ runtime in and imports none of their DLLs
  (`VCRUNTIME140.dll`, `MSVCP140.dll`, the UCRT). `opencascade-sys` builds
  OpenCASCADE with the same runtime and names it in its build
  configuration, so a build or prebuilt archive with the other runtime is
  never linked. Debug builds use the release runtime as well, as Rust always
  does. A `RUSTFLAGS` variable replaces these flags and turns it off

**Patched wgpu-hal:**
- `[patch.crates-io]` takes `wgpu-hal`, `naga` and `wgpu-types` from the
  `maximmaxim345/wgpu` fork (wgpu v27.0.4 plus one commit on branch
  `fix/gl-msaa-resolve-scissor`), until upstream ships the GL MSAA resolve fix

**Native pinch on macOS:**
- iced 0.14 drops winit's touchpad pinch events, so `native_pinch.rs`
  installs an `AppKit` local event monitor that forwards their
  magnification. The shell feeds it to the viewport as a ctrl + pixel
  scroll, only on a shown document page while the pointer rests on the free
  part of the viewport. Drop it once iced forwards pinches

**Native quit on macOS:**
- Quit in the app menu, Cmd+Q and the Dock end the app through
  `terminate:`, which exits before iced runs another update, so
  `native_quit.rs` adds `applicationShouldTerminate:` to winit 0.30's
  `WinitApplicationDelegate` class at runtime. It cancels the quit and the
  shell closes its window like the close button (`close_window`), saving
  the camera and pending changes. A quit carrying a quit reason (a logout,
  restart or shutdown) still ends the app at once. Drop it once iced or
  winit answer `applicationShouldTerminate:`

**C++ Autocomplete in occara:**
- Run `touch cpp && bear -- cargo build` in `crates/occara/` to generate `compile_commands.json` for C++ language servers

## Development Guidelines

### Code Quality

- Clippy warnings are treated as errors in CI
- Use `#[warn(clippy::nursery)]` and `#[warn(clippy::pedantic)]` in crates
- Documentation warnings are errors
- Formatting is default `rustfmt` (no `rustfmt.toml`). Run `cargo fmt`
- Every crate `lib.rs` opens with the same lint header:
  ```rust
  #![warn(clippy::nursery)]
  #![warn(clippy::pedantic)]
  #![allow(clippy::module_name_repetitions)]
  #![allow(clippy::cognitive_complexity)]
  ```
- **Errors**: use `thiserror` with one error enum *per fallible operation* (e.g. `ComputeError`, `ConnectError`, `AddError`), not a single crate-wide error. `#[error("…")]` messages are full, capitalized sentences. `anyhow` is only for internal dynamic-node code, never the public library surface.
- **`expect()` messages** state the invariant being relied on (`.expect("already checked above")`), not "should never happen"
- **Tests** live in `tests/` integration directories, split by concern (`caching.rs`, `thread_safety.rs`, `undo_redo.rs`). Do **not** add inline `#[cfg(test)] mod tests`: `ci/check-inline-tests.sh` fails on a test in `src/`. Shared fixtures go in `tests/common/`. Every test program links the whole kernel, so a larger crate joins its test files into a few: name a new file in one of its `tests/suites/*.rs` (the same script fails on a file no suite names). To run one file, find its suite with `rg -F '../align.rs' crates/cadara/tests/suites`, then select the suite before filtering by module with `cargo nextest run --all-features -p cadara --test suite_1 align::`. This avoids linking the other suites, and `--all-features` reuses the crates `cargo make verify` and the debug build compiled. Still run `cargo make verify` before committing. Runnable doctests in crate-level `//!` docs are encouraged.
- **Part and Assembly workspace tests** drive `cadara_lib::harness::WorkspaceHarness` in `crates/cadara/tests/part_workspace.rs` and `assembly_workspace.rs`: debug driver messages and sketch clicks without a window (`docs/architecture.md` section 3.9).
- **Layers**: only the UI crates (`cadara`, `icara`, `viewport`, `workspace`, `workspace-kit`, `part-workspace`, `assembly-workspace`, `drawing-workspace`, `modeling-workspace`) depend on an iced or wgpu crate or on a UI crate, also through dev, build or web only dependencies. `ci/check-layers.sh` checks every other workspace crate and names the UI crates and `web-check`, whose tests run the app, so a new front end, view or workspace crate is added there (`docs/architecture.md` section 4). It also fails when a crate `scene` is made from depends on `scene`, and when the dependency diagram in `docs/architecture.md` is behind the manifests. It and the inline test check run in `cargo make verify` and CI.
- **The clock**: code of the web build reads the time with `web_time` or, in a UI crate, `iced::time`. `std::time::Instant::now` and `SystemTime::now` compile there and panic in the browser. `cargo make check-web-clock` runs clippy on the web build to refuse them, and CI runs it too. Native only code and tests may use `std::time`.
- **Thread safety is a load-bearing invariant**: public types are generally `Send + Sync`, and crates exposing shared/concurrent types (`computegraph`, `project`, `model-cache`, `model-mesh`, `modeling-module`, `assembly-module`, `materials`, `sketch-solver`, `scene`, `sync`, `view-lines`, `joining`, `connection`, `session`, `occara`) carry a `tests/thread_safety.rs`. Add one when introducing such a type.
- **Dependencies** are gated by `cargo-deny` (`deny.toml`) in CI. The project is AGPLv3 and only licenses on the allowlist pass. A new dependency with an unlisted license fails CI; add it to `deny.toml` or pick another crate.
- Common derives are `Debug`, `Clone`, `PartialEq`, `Serialize`, `Deserialize`. Prefer one file per concept in a crate.

### Saved formats

- Saved projects stay compatible from the user test build of 2026-11-30 on:
  a project saved by that build or a later one opens and builds in every
  later version. A change to a serialized type (the project log, a
  transaction's `Args`, `PersistentData`, `PersistentUserData`, the
  `.hinagata` export) raises a version, also when it only adds a field with
  a default or a variant: the module's `Module::version()` for its args and
  drafts, `FORMAT_VERSION` (`crates/project/src/format.rs`) for the project
  log and the container. An addition with a default needs no migration
  step, any other change comes with one
- A migration is a step from one version to the next: a format step in
  `FORMAT_STEPS` (`crates/project/src/migration.rs`), a module step in its
  `Module::migrate_args`, `migrate_user_args` or `migrate_draft`, which
  loading runs on the JSON before deserializing
- How changes apply, topological names and the camera convention belong to
  the format too (`docs/specs/saved-format.md` section 11, which lists the
  tests guarding it)

### Working with OpenCASCADE

- occara is incomplete - add functionality incrementally as needed
- Every bridge function that can throw is declared `Result` in `ffi.rs`, and
  `include/cxx_wrapper.hpp` turns any C++ exception into an error naming its
  type, on native and wasm. `opencascade-sys` keeps OCCT's own `Raise_if`
  checks (range, type, not done), so those throw too, and neither the kernel
  nor the bridge may be compiled with `No_Exception`. OCCT rarely checks for
  a null shape or handle, so guard those in the wrapper
- See `crates/occara/src/make_bottle.rs` for complete usage example

### Module Development

When creating a new module:
1. Define data structures for each of the 4 data sections (all must be `Serialize + Deserialize + Clone + Default + Debug + PartialEq`)
2. Implement `DataSection` trait for each section:
   - Define `Args` type for transactions (must be `Serialize + Deserialize + Clone + Debug + PartialEq + Hash`)
   - Implement deterministic `apply(&mut self, args: Self::Args)` method
   - Implement `undo_history_name(args: &Self::Args) -> String`
3. Implement `Module` trait with a **unique UUID**: generate a fresh one with a tool (e.g. `uuidgen`), then embed the literal via the `uuid!()` macro
4. Register the module in `modules::registry` (`crates/modules/src/lib.rs`), which the app, the web worker, `WorkspaceHarness` and the tests that need every module use, and in the registries other tests build for themselves, before creating project views
5. See `crates/modeling-module` for a complete example

### Viewport Plugin Development

Viewport plugins are ComputeGraph nodes that build scene graphs:
1. Create a struct for your plugin (must be `Clone + Debug + PartialEq`)
2. Use `#[node(PluginName -> (scene, output))]` macro to implement the plugin
3. In the `run()` method:
   - Create a new `ComputeGraph`
   - Add model, operation, and render nodes
   - Connect nodes to build the pipeline
   - Return `SceneGraphBuilder` with initial state, render node, and update node ports
4. Return the plugin from the workspace's `Workspace::viewport_plugins()`
5. See `crates/modeling-workspace/src/viewport.rs` for complete example

### Working with ComputeGraph

When creating custom nodes:
1. Define a struct for your node (must be `Clone + Debug + PartialEq`)
2. Use `#[node(NodeName)]` or `#[node(NodeName -> output_name)]` macro
3. Implement `run(&self, param1: &Type1, param2: &Type2) -> OutputType`
4. Input parameter names become port names (e.g., `param1` → `node.input_param1()`)
5. Output types implementing `PartialEq` will be cached (use `-> !` to opt out)
6. Connect nodes with `graph.connect(from_port, to_port)`
7. A slow node returns `Background<T>` (its port has type `T`): the work
   runs through the context's spawner while the node's last output stands
   in, and `ComputationCache::pending` says whether any still runs
   (`docs/specs/pending-nodes.md`)

### UI Development

Product principles every UI change is judged against:
- Powerful and easy at once: a first-time CAD user is not overwhelmed, and a
  user coming from Fusion, Onshape or SolidWorks understands it right away
- Documents have a kind, set by the module of their primary data: a Part
  models one design (several bodies allowed), an Assembly places and joins
  parts and can model its own parts inline (`docs/specs/document-kinds.md`)
- Autosave only, there is no Save button
- The selection made before a tool seeds that tool's inputs
- No active tool means select
- Every number in the UI has a label and a unit
- Workflow comes before visual polish

- `App::document_page()` (`crates/cadara/src/document_page.rs`) is an
  `iced::widget::stack`: the fullscreen viewport shader sits at the bottom,
  the workspace's `Panels` and the shell's layers float above it (header with
  tab bar and toolbar groups, the title box over the workspace's side panels,
  the workspace's dialogs and tips). The first toolbar group is the shell's
  history group with Undo and Redo, labeled by the workspace's `History`.
  The stack delivers events topmost-first and stops on capture, so buttons
  never leak clicks into the viewport.
- Build controls from `icara` (`pill_button`, `segment_button`,
  `labeled_button`, `tab`, `panel`, `dialog_footer`, `toolbar_group`); palette
  constants and container styles live in `icara::theme`. Follow the look the app has today and
  choose what is clearest for the user. `docs/mockups/*.png` are the first design drafts, not a
  standard to match.
- A text the user sees goes into `texts/en/<area>.ftl` with a note for translators, never into code (`docs/specs/texts.md`). `crates/texts/tests/literals.rs` fails on one in code, but for the files in `texts/not-moved.txt`, which only gets shorter.
- After any UI change, verify with the debug driver and a screenshot, not
  just by compiling.
- A change to what the user sees or does updates the spec in `docs/specs/`
  that describes it.

## Where behaviour is specified

Each file in `docs/specs/` describes one area of what the user sees and does:

- `align.md`: Align in the Move step of a Part, which lays a face or round edge of a body on another face, a round edge or a plane
- `assembly.md`: inserting parts, moving them, joints, motion links, grounding, limits, parameter overrides per instance, flexible sub-assemblies and the parts inside a placed Assembly
- `assembly-parameters.md`: the parameters of an Assembly, expressions in its numbers and inline parts reading them
- `attachments-and-step-import.md`: imported files kept in the project, STEP import and the `.hinagata` export
- `background-rebuild.md`: step reuse and builds that run off the drawing thread
- `branches.md`: branches of a project in History, switching, Branch from here and the merge review
- `coil.md`: the Coil step, springs and helical cuts around an axis
- `comments.md`: comments pinned to faces, edges and documents, what they save and how a pin follows its face, and the card, the pins and the Comments panel of a Part and an Assembly
- `combine.md`: the Combine step joining, cutting or intersecting existing bodies
- `copy-to-project.md`: copying a document with everything it uses into another project
- `contour-flange.md`: the Contour flange step, a bent sheet along an open sketch curve
- `delete-face.md`: the Delete face step removing holes, pockets, bosses, fillets and chamfers of any body
- `convert-to-sheet.md`: the Convert to sheet step, a hollow body of flat walls made into a sheet with bends and rips
- `design-panel.md`: the Design tree, the Parts and Parameters panels and the document title
- `document-kinds.md`: Part, Assembly and Drawing documents, their data, inline parts and the workspace boundary
- `draft.md`: the Draft step, faces tilted about a neutral plane
- `drag-constrain.md`: point and curve drags, automatic constraints and driven dimensions
- `drawings.md`: Drawing documents, sheets with views of parts and assemblies, their dimensions, notes, title block and export
- `duplicate.md`: duplicating a Part or Assembly document, what the copy holds and what it leaves behind
- `dxf-import.md`: importing the lines, arcs and circles of a DXF file into a sketch
- `edge-pick-preview.md`: the Fillet and Chamfer preview while their edges are picked
- `edit-in-place.md`: editing a placed part with the Part's tools inside its Assembly, with each placement's overrides
- `export.md`: STEP, STL, 3MF and OBJ export of Parts and Assemblies, DXF export of a flat face, a sketch or a view
- `flat-pattern.md`: the Flat pattern tool, which lays a bent sheet flat, its warnings and its DXF file
- `flange.md`: the Flange step, walls bent up from the edges of a sheet with their reliefs and corners
- `framing.md`: when the camera frames the scene on its own, and the free area
- `gear.md`: the Gear step, a gear, ring or rack with straight teeth, and where a second gear runs with it
- `goals.md`: the goals the tool search finds beside the tools and the card with their steps
- `history.md`: the History timeline of a document and opening an earlier state read only
- `hole.md`: the Hole step
- `history-semantics.md`: what a new entry records of what its writer had seen, sessions across branch switches, frozen merges, forks, pins and duplicates, conflicts and their review, Undo inside a merge, user state across branches, data with a fixed id created on first use, the branch list and what a peer can do between two packets
- `interference.md`: the Interference tool, which lists the parts of a Part or an Assembly that overlap, nearly touch or touch
- `joining.md`: how two devices find each other for a session, the code, the connection settings and coming back
- `joint-alignment.md`: joint snap frames, aligning by edge or axis and moving jointed parts
- `joint-snaps.md`: the snaps a joint offers on arcs, holes, cylinders and spheres
- `lessons.md`: the guided lessons, who is offered the first one, the Learning Center, the card and when a step is done
- `lid.md`: the Lid step making a plate with a lip for the rim of a hollow body
- `materials.md`: materials and mass of bodies: the material library, the Material dialog, drawing, mass and the colors of an export
- `mcp.md`: desktop assistants over MCP: connecting one, its access and own branch, what it can read, edit and export, History and Revert of its batches and the bounds of a call
- `move-face.md`: the Move face step moving or turning faces of any body, with the faces around them following
- `named-views.md`: views saved under a name in a document, recalled on any screen shape, and the render setup that holds them
- `naming.md`: stable names for faces and edges and how picks are repaired
- `offset-face.md`: the Offset face step moving faces of any body along their normals
- `pending-nodes.md`: values computed away from the drawing thread and stopping a build
- `picking.md`: what a click picks, the pick list, Plane and Axis fields and how the selection seeds a tool
- `print.md`: the 3D print dialog, which lays parts flat on a printer's plate and opens them in a slicer
- `projects.md`: the Projects page, project and folder management and document tabs
- `ray-traced-view.md`: the Ray traced view, its studio floor, guides and preview finish
- `reference-images.md`: reference images on a plane and their calibration
- `rib.md`: the Rib step, walls from open sketch curves
- `saved-format.md`: the project file, versions, user data, the recovery file and compatibility
- `scale.md`: the Scale step making bodies larger or smaller
- `section-measure.md`: the Section and Measure tools
- `sessions.md`: inviting people with a code, roles, other people's drafts and editing offline in a live session
- `settings.md`: the settings of the app and where a document keeps its own
- `sketch.md`: sketching, constraints, dimensions, drawing tools and selection feeding Extrude
- `sketch-fillets.md`: fillets and chamfers inside a sketch
- `sketch-offset.md`: offset copies of sketch curves
- `sketch-patterns.md`: mirror, linear and circular patterns inside a sketch
- `sketch-polygons.md`: regular polygons that stay editable
- `sketch-splines.md`: splines through points, their arms and Tangent at their ends
- `sketch-ellipses.md`: ellipses and elliptical arcs, their sizes and what takes them
- `sketch-text.md`: texts on a line, an arc or a spline, their dialog, fonts, own font files and how their letters build
- `sketch-transform.md`: moving, turning, scaling and copying sketch curves
- `sketch-trim.md`: the sketch Trim and Extend tools
- `split.md`: the Split step cutting bodies into separate parts
- `steps.md`: what every dialog shares: Esc, the status block, failures, undo and previews, and the Datum types
- `sweep-loft.md`: sweep twist, taper, orientation and guide rail, and the loft centerline
- `sweep-path.md`: the Sweep path and chain selection
- `sync.md`: what peers of one project send each other, how a lost connection carries on and the bounds on what a peer accepts
- `texts.md`: where the texts of the app are, the notes for translators, the language in use and what is never translated
- `thicken.md`: the Thicken step growing picked faces into a solid of one thickness
- `thread.md`: the Thread step, real screw threads on rods and in holes for printing, and their play
- `ux-core.md`: gestures, handles, the suggestion bar, the view cube, screen sizes, touch
  and screen readers
- `web.md`: what is particular to the app in a browser

`docs/debug-driver.md` lists every debug driver command and message.

## Contribution Conventions

### Agent Restrictions

- **Do not open issues or pull requests.** You may *draft* them with the `-w`/`--web` flag (e.g. `gh pr create -w`, `gh issue create -w`) when explicitly asked, which opens the draft for the user to review and submit. You never submit it yourself.
- **Do not create comments on GitHub** (issue comments, PR comments, or review comments).
- **Do not push changes** to any branch without the user's explicit permission. Asking you to open a PR (e.g. via `gh pr create -w`) counts as permission for the single push that PR requires. It is a one-time allowance, not standing consent. Every later push needs its own explicit permission.

### Commits

- **Conventional Commits with a scope**: `type(scope): description`
- Types in use: `feat fix refactor chore docs test ci build`
- **Scope is the crate folder name** (`viewport`, `occara`, `computegraph`, `project`, `wasm-libc`, …) or `ci`/`docs`. Omit the scope only for genuinely cross-cutting changes (`build:`, `chore:`)
- A change spanning crates may list **multiple comma-separated scopes**: `refactor(module,project): rename data section types`
- Backtick identifiers in the subject: ``refactor(computegraph): remove `compute_with_context` ``
- Subject-only by default, imperative mood. Add a body only when the *why* isn't obvious from the diff
- Split work into **atomic commits**: keep refactor commits separate from feature commits, each commit must compile

### Pull Requests

- **PR title must pass semantic-PR lint**: same `type(scope): description` format. The scope must be a crate name or `ci`/`docs` or CI fails
- PR titles follow the same backtick-for-identifiers rule as commit subjects: ``feat(project): add `TrackedProjectView` ``
- **Branch naming**: `type/kebab-description` (e.g. `feat/cache-scene-graph`, `fix/wasm-exceptions`, `refactor/move-from-autocxx-to-cxx`)
- **Description**: short plain prose, 2 to 4 sentences, no headings. What it does, then why or what else it fixes, then known limitations or how-to-test. Link issues with `Closes #N` (or inline `#N` for remaining work). `chore`/`docs` PRs may have an empty body; `feat`/`refactor` PRs should have one. `.github/pull_request_template.md` holds only a reminder of these rules, as a comment to delete
- **Pictures**: a change the user sees carries before and after pictures or a short clip, made with the debug driver where it can show the change. They show only models built through the driver, never a user's or tester's files
- CI **blocks autosquash commits** (`fixup!`/`squash!`). Clean up history *before* pushing

### Before you open a pull request

- `cargo make verify` passes on the tip, and every commit compiles
- A change to sketching, dragging or the solver also passes the drag scenarios, 29 recorded drags that run in seconds: `cargo nextest run --all-features -p cadara --test drag_scenarios`
- A change to code that is part of the web build also builds for the web (`cargo make build-wasm-dev`) and passes `cargo make check-web-clock`, and `cargo make test-wasm` passes when it touches what replays or saves a project. `cargo make bundle-web` builds the release web app as one HTML file in `target/web-bundle`, to try it in a browser or on a phone
- A change to what the view draws is compared picture by picture with the base: shoot the states of `crates/shots/scripts` twice with a build of the base and once with the tip, then `cargo make shots compare TIP BASE1 BASE2` (`docs/debug-driver.md`, Picture comparison). Every shot matches a base run, or the description says which differ and why
- A change that may cost frame time is measured with the driver's `timing start` and `timing stop PATH` on the base and on the tip (`docs/debug-driver.md`, Frame timing), and the description gives both numbers
- A change the user sees is driven in the real app with the debug driver, at a wide window and at phone size, and its spec in `docs/specs/` says what it does now

### Merging

- PRs merge as **merge commits with feature-branch history preserved** (not squashed, not rebased)
- Every individual commit therefore lands on `main`, so keep each one clean and atomic, not just the PR as a whole

## Key Examples

- occara API: `crates/occara/src/make_bottle.rs` builds a bottle with threads (profiles, mirroring, extrusion, filleting, fusion, shelling, lofting) with the high-level API
- Project system: the crate docs of `crates/project/src/lib.rs` show project creation, module registration, documents and applying transactions, `modules::registry` (`crates/modules/src/lib.rs`) registers the app's modules, a workspace applies the changes of its tab with `Context::commit` (`crates/workspace/src/context.rs`), and the shell applies its own with `App::edit_project` (`crates/cadara/src/project_io.rs`)
- Viewport plugins: `crates/modeling-workspace/src/viewport.rs` shows scene graph construction with ComputeGraph nodes, the model → meshing → rendering pipeline and the update and render ports
- ComputeGraph: `crates/computegraph/src/lib.rs` has extensive documentation and examples, and the crate tests show node patterns and caching behavior

What works today and what is planned is in [README.md](README.md).
