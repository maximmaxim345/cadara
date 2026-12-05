# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

CADara is an early-stage parametric CAD application built with Rust, OpenCASCADE, iced, and wgpu. The project uses a modular architecture with:

- **Projects**: Containers for documents with version control
- **Documents**: Collections of data, with a primary data whose module sets the document's kind (Part, Assembly)
- **Data**: Described by modules, defining their structure and operations
- **Modules**: Define data structures and operations (see `module` trait)
- **Workspaces**: Used to "open" and work with data, providing associated tools (for modifying data) and viewport plugins (for UI/visualization)

## Build System & Commands

CADara uses `cargo-make` as its primary build tool. All commands should be run from the repository root.

**Run frequently:** `cargo make verify`

Run this after making major changes and always before committing. It runs tests, linting, docs, formatting, spell-check, and dependency checks. Catching issues early saves time.

**For comprehensive verification:** `cargo make verify-all`

Includes everything in `verify` plus slower tests (e.g., comparing Rust vs C++ make_bottle implementations). Use before major commits or when changing core functionality.

### Essential Commands

**Individual verification tasks:**
```bash
cargo make run-tests          # Run tests with nextest
cargo make lint               # Run clippy with -D warnings
cargo make docs               # Generate docs with warnings as errors
cargo make spell-check        # Run typos checker
```

**Native Development:**
```bash
cargo run -p cadara           # Run the main application (opens GUI window)
cargo build --release         # Build release version
```

**WASM Development:**
```bash
cargo make dev                # Build WASM (dev) and start server on :8080
cargo make debug              # Build WASM with debug info and serve
cargo make build-wasm-dev     # Build WASM target only (development)
cargo make test-wasm          # Run WASM-specific tests
```

WASM support is now functional with full testing enabled. Tests run in both native and WASM contexts. Only run `cargo make test-wasm` if specifically requested or when working on WASM-related changes.

### Running Single Tests

```bash
cargo nextest run -p <crate-name> <test-name>
cargo nextest run -p computegraph test_basic_node
```

## GUI Debugging: Drive the Real App

The app has a built-in automation driver so agents can verify GUI behavior
without OS-level screen recording or accessibility permissions. This is the
required way to verify UI changes: launch the app, drive it, screenshot it,
and **look at the screenshot**.

Native builds with debug assertions compile the driver, so
`cargo build -p cadara` has it while `cargo build --release` and the web
builds do not. `--features debug-driver` adds it to a native release build
for measuring (`cargo build --release -p cadara --features debug-driver`).

### Protocol

Launch with `CADARA_DEBUG_DRIVER=<path>` pointing at a command file. Every
20 ms tick the app reads the file, deletes it, and executes its lines in file
order (lines after `ui*` or `key` lines wait a tick for their replay, and
`shot`, `dump` and `meshdump` wait a tick after other lines, so they see
those lines drawn):

- `move X Y` / `press` / `release` / `rpress` / `rrelease` - synthetic mouse
  events in window-logical coordinates, injected through the same pipeline as
  real input. These reach ONLY the viewport, never iced widgets, and count
  as the last pointer input like `touch` does
- `uimove X Y` / `uipress` / `uirelease` / `uirpress` / `uirrelease` /
  `uiscroll DY` - synthetic mouse events replayed into the whole widget
  tree, so real buttons, pills, text inputs, and context menus are clickable
  (use these to test UI controls end to end)
- `key NAME [cmd|ctrl|shift]...` - key press (`Escape`, `Delete`,
  `Backspace`, `Enter`, or a character, e.g. `key f`) replayed into the
  whole widget tree, then to the app's shortcuts when no widget captured it
- `hold [cmd|ctrl|shift]...` - holds these modifiers for the viewport and
  the widget tree until the next `hold` (`hold` alone lets go), so a
  `press`, `move` or `release` runs with them held
- `scroll DY` - wheel scroll (zoom)
- `pixelscroll DX DY [ctrl|shift]` - pixel scroll in physical pixels, as
  a touchpad sends, with the modifiers held for it
- `touch ID down|move|up|lost [X Y]` - synthetic fingers in
  window-logical coordinates, viewport only like `press`. `uitouch` takes
  the same arguments and replays into the whole widget tree (taps need
  `down` and `up` in one file, a press held 0.5 s is a long press)
- `pinch M` (macOS) - a native touchpad pinch of magnification M
- `resize W H` - resize the window to W x H logical pixels
- `shot PATH` - write a screenshot as raw RGBA (`u32le width, u32le height,
  pixels`), taken via `iced::window::screenshot`
- `dump` - log the data of the tab on screen and its kind, pick/selection
  state (`active_field`, `pick_mode`, selection count) and the open draft's
  undo and redo depth at ERROR level
- `meshdump` - log the pickable faces and edges of the current document, and
  the unnamed edges it draws but never picks, at ERROR level
- `msg NAME` - dispatch an application message by name, e.g. `msg add:sketch`,
  `msg plane:xy`, `msg tool:rect`, `msg value:10`, `msg finish`, `msg undo`.
  Every message, by area, is listed in `docs/debug-driver.md`

Write commands atomically (write to a temp file, then `mv` onto the command
path), then poll until the file disappears plus ~0.3 s for the tick to apply.

### Typical session

The app starts on the Projects page and autosaves every opened project into
its folder in the projects root (`<name>/project.log`). Always point
`CADARA_PROJECTS_DIR` at a scratch folder so debug sessions never write
into the user's `~/CADara`. An empty projects folder starts with the
example project `Examples` (`ui::example`, `docs/specs/projects.md`), so
a fresh scratch folder lists one project. `msg save` forces
pending changes to disk. Set `CADARA_BACKGROUND=1` alongside the driver to
keep the window hidden, so the app never takes focus from the user. It still
renders, `shot` still captures real pixels, and all driver input still works.

```bash
S=/tmp/cadara-debug
mkdir -p "$S/projects"
cargo build -p cadara
CADARA_DEBUG_DRIVER="$S/cmds" CADARA_PROJECTS_DIR="$S/projects" CADARA_BACKGROUND=1 ./target/debug/cadara &
sleep 4
printf 'msg newproject:Personal\nmsg newdoc\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'msg add:sketch\nmsg plane:xy\nmsg tool:rect\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'move 450 350\npress\nrelease\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'move 600 450\npress\nrelease\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'shot %s/shot.raw\n' "$S" > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
```

`msg newdoc` creates and opens a Part, `msg newassembly` an Assembly.
Sketches are drafts: `msg add:sketch` asks for a plane, and `msg finish`
accepts the sketch and leaves sketch editing, so draw before it. The
rectangle tool takes two clicks (or one drag), one per corner.

Convert the raw screenshot to PNG with stdlib-only Python (read `w`/`h` from
the 8-byte header, wrap rows with filter byte 0, zlib-compress into a minimal
IHDR/IDAT/IEND PNG), then read the PNG to actually inspect the UI state.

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
- Kill leftover instances before relaunching: `pkill -f target/debug/cadara`.
- A model build that takes longer than a frame runs on its own thread, on
  the web every build in a Web Worker (`crates/cadara/src/builds.rs`,
  `crates/cadara/src/worker.rs`, `docs/specs/background-rebuild.md`) while
  the view keeps the model it showed, and keeps the mesh it drew while the
  mesh of a landed model is made (`docs/specs/pending-nodes.md`). `shot`, `dump` and `meshdump` wait
  for the builds the lines before them start to land and for the tab to
  draw their mesh, also in the same command file (at most 5 s,
  `docs/debug-driver.md`).

### Where behaviour is specified

User-facing behaviour lives in `docs/specs/`, not here.

## Architecture

### Workspace Structure

The project is organized as a Cargo workspace with the following key crates:

- **`cadara`**: Main iced application, integrates all components, runs update loop.
  The shell (window, Projects page, tabs, header and history group, title
  box, autosave, recovery file, thumbnails, import and export, debug driver)
  lives in `crates/cadara/src/*.rs`, the Part workspace in
  `crates/cadara/src/part.rs` and `crates/cadara/src/part/`, the Assembly
  workspace in `crates/cadara/src/assembly.rs` and
  `crates/cadara/src/assembly/`, and `crates/cadara/src/workspaces.rs` maps
  a module to its kind and dispatches to the workspace of a tab
- **`opencascade-sys`**: Low-level FFI bindings to OpenCASCADE C++ library
- **`occara`**: High-level safe Rust API wrapping OpenCASCADE for B-Rep operations
  - `geom` module: Points, Vectors, Directions, Surfaces, Curves
  - `shape` module: Edges, Wires, Faces, Solids, boolean operations (fuse, fillet, extrude, shell, etc.)
- **`computegraph`**: Core computation DAG framework with caching (powers viewport)
- **`viewport`**: Rendering and scene graph system using plugins and compute graphs
- **`module`**: Module system trait definitions for document data sections and transactions
- **`project`**: Project, document, and data management with change tracking and undo/redo
- **`workspace`**: The `Workspace` trait between the shell and a workspace,
  with its `Context`, `ViewContext`, `Request`, `Panels`, `History` and `Embedding`
- **`modeling-module`**: Concrete module implementation for parametric modeling features
- **`modeling-workspace`**: The modeling viewport plugin (rendering, picking,
  camera, manipulators) the Part workspace draws with
- **`icara`**: Widget library and design language of the UI (light paper theme,
  outlined floating panels, serif headings, pill/tab/segment buttons). The look
  follows `docs/mockups/*.png`; new UI goes through `icara` styles, not ad-hoc
  iced styling
- **`sketch-solver`**: Levenberg-Marquardt constraint solver for 2D sketches

### Core Architectural Concepts

#### ComputeGraph System

The `computegraph` crate provides a DAG-based computation framework that:
- Executes nodes in dependency order
- Caches intermediate results to avoid redundant computation
- Dynamically rebuilds the graph each frame (viewport use case)
- Supports typed and untyped node connections

Custom nodes are defined using the `#[node]` macro. The graph automatically handles type checking, caching, and execution scheduling.

#### Viewport Pipeline

The viewport uses a plugin-based architecture where **plugins are themselves ComputeGraph nodes**:
- **Viewport Plugins**: Implemented using the `#[node]` macro, added by workspaces
- Each plugin builds a scene graph (which is also a `ComputeGraph`)
- Scene graphs contain:
  - **Model nodes**: Build geometry from project data
  - **Operation nodes**: Transform data (e.g., meshing)
  - **Render nodes**: Output rendering primitives (connected to special render ports)
  - **Update nodes**: Handle input events (connected to special update ports)
- The final scene graph is executed each frame with automatic caching
- Example: `ModelingViewportPlugin` creates nodes for model → meshing → rendering pipeline

#### Module System

Modules define document data and how it can be modified:
- **Data Sections**: Four types implementing `DataSection` trait:
  - `PersistentData`: Saved to disk, tracked in undo/redo
  - `PersistentUserData`: User-specific, saved, tracked in undo/redo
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
  `crates/cadara/src/workspaces.rs`)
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
- Example: `PartWorkspace` (`crates/cadara/src/part.rs`) models a part with
  sketches, steps, the Design tree and the Parts and Parameters panels

#### Project System

The `project` crate provides comprehensive project management with version control:
- **Project**: Root container storing complete change history in a chronological log
- **ProjectView**: Read-only snapshot created by replaying the log
- **ChangeBuilder**: Records atomic change sets to be applied to the project
- **Documents**: Contain data sections organized hierarchically, one of them the primary data whose module is the document's kind
- **Data**: Individual module instances within documents
- **Change Tracking**: Every change to persistent data is logged with:
  - User and session information
  - Branch and checkpoint support (partially implemented)
  - Complete undo/redo history (in development)
- **Workflow**: Create `ProjectView` → make changes via `ChangeBuilder` → apply to `Project` → create new view
- Designed for multi-user collaboration with offline support

#### occara (OpenCASCADE Bindings)

Provides Rust access to OpenCASCADE B-Rep kernel:
- C++ wrapper layer (parse-able subset of C++) for performance-critical code
- Rust bindings generated via `cxx`
- Safe, idiomatic Rust API layer on top
- WASM support with specialized build configuration

### Important Build Details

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
- Run `touch cpp && bear -- cargo build` in `crates/occara/`
- Generates `compile_commands.json` for C++ language servers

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
- **Tests** live in `tests/` integration directories, split by concern (`caching.rs`, `thread_safety.rs`, `undo_redo.rs`). Do **not** add inline `#[cfg(test)] mod tests`; the repo has none. Shared fixtures go in `tests/common/`. Runnable doctests in crate-level `//!` docs are encouraged.
- **Thread safety is a load-bearing invariant**: public types are generally `Send + Sync`, and crates exposing shared/concurrent types (`computegraph`, `project`, `occara`) carry a `tests/thread_safety.rs`. Add one when introducing such a type.
- **Dependencies** are gated by `cargo-deny` (`deny.toml`) in CI. The project is AGPLv3 and only licenses on the allowlist pass. A new dependency with an unlisted license fails CI; add it to `deny.toml` or pick another crate.
- Common derives are `Debug`, `Clone`, `PartialEq`, `Serialize`, `Deserialize`. Prefer one file per concept in a crate.

### Saved formats

- Saved projects stay compatible from the user test build of 2026-11-30 on:
  a project saved by that build or a later one opens and builds in every
  later version. A change to a serialized type (the project log, a
  transaction's `Args`, `PersistentData`, `PersistentUserData`, the
  `.cadara` export) is additive with a default, or comes with a migration
  and a `FORMAT_VERSION` bump (`crates/project/src/format.rs`)
- How changes apply, topological names and the camera convention belong to
  the format too (`docs/specs/saved-format.md` section 11, which lists the
  tests guarding it)

### Working with OpenCASCADE

- occara is incomplete - add functionality incrementally as needed
- Every bridge function that can throw is declared `Result` in `ffi.rs`, and
  `include/cxx_wrapper.hpp` turns any C++ exception into an error naming its
  type, on native and wasm. OCCT's Release build drops its `Raise_if` checks
  (range, null, not done), so guard in the wrapper what only those would catch
- See `crates/occara/src/make_bottle.rs` for complete usage example

### Module Development

When creating a new module:
1. Define data structures for each of the 4 data sections (all must be `Serialize + Deserialize + Clone + Default + Debug + PartialEq`)
2. Implement `DataSection` trait for each section:
   - Define `Args` type for transactions (must be `Serialize + Deserialize + Clone + Debug + PartialEq + Hash`)
   - Implement deterministic `apply(&mut self, args: Self::Args)` method
   - Implement `undo_history_name(args: &Self::Args) -> String`
3. Implement `Module` trait with a **unique UUID**: generate a fresh one with a tool (e.g. `uuidgen`), then embed the literal via the `uuid!()` macro
4. Register module in `ModuleRegistry` before creating project views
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
  history group with Undo and Redo, labeled by the workspace's `History`,
  whose `undo_name` and `redo_name` name what their tips reach ("Undo
  Sketch 1 (Cmd+Z)", plain while a draft is open):
  `Document` (with Export, which the title box menu also has and Compact
  and Phone keep only there and in the tool gallery) in model mode and in
  an Assembly without an open dialog, `Sketch` with the sketch's own history in sketch mode. The stack
  delivers events topmost-first and stops on capture, so buttons never leak
  clicks into the viewport.
- Build controls from `icara` (`pill_button`, `segment_button`,
  `labeled_button`, `tab`, `panel`, `dialog_footer`, `toolbar_group`); palette
  constants and container styles live in `icara::theme`. Match `docs/mockups/*.png` before inventing
  new visuals.
- After any UI change, verify with the debug driver and a screenshot, not
  just by compiling.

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
- **Description**: short plain prose, 2 to 4 sentences, no template. What it does, then why or what else it fixes, then known limitations or how-to-test. Link issues with `Closes #N` (or inline `#N` for remaining work). `chore`/`docs` PRs may have an empty body; `feat`/`refactor` PRs should have one
- CI **blocks autosquash commits** (`fixup!`/`squash!`). Clean up history *before* pushing

### Merging

- PRs merge as **merge commits with feature-branch history preserved** (not squashed, not rebased)
- Every individual commit therefore lands on `main`, so keep each one clean and atomic, not just the PR as a whole

## Key Examples & Learning Resources

**Understanding occara API:**
- `crates/occara/src/make_bottle.rs` - Complete example building a bottle with threads
  - Shows: profiles, mirroring, extrusion, filleting, fusion, shelling, lofting
  - Demonstrates high-level ergonomic API

**Understanding Project System:**
- `crates/cadara/src/lib.rs` - Main app showing full integration
  - Project creation and module registration
  - Document and data management
  - Transaction application workflow
  - Viewport integration

**Understanding Viewport Plugins:**
- `crates/modeling-workspace/src/viewport.rs` - Complete viewport plugin
  - Shows scene graph construction with ComputeGraph nodes
  - Model → meshing → rendering pipeline
  - Update and render node port wiring

**Understanding ComputeGraph:**
- `crates/computegraph/src/lib.rs` - Extensive documentation and examples
- Crate tests show various node patterns and caching behavior

## Current Implementation Status

See [README.md](README.md) for current implementation status and roadmap.

**Important:** When implementing features, verify against actual code in `crates/`, not design documents.
