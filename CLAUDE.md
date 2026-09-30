# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

CADara is an early-stage parametric CAD application built with Rust, OpenCASCADE, iced, and wgpu. The project uses a modular architecture with:

- **Projects**: Containers for documents with version control
- **Documents**: Collections of data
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

### Protocol

Launch with `CADARA_DEBUG_DRIVER=<path>` pointing at a command file. Every
20 ms tick the app reads the file, deletes it, and executes its lines:

- `move X Y` / `press` / `release` / `rpress` / `rrelease` - synthetic mouse
  events in window-logical coordinates, injected through the same pipeline as
  real input. These reach ONLY the viewport, never iced widgets
- `uimove X Y` / `uipress` / `uirelease` / `uirpress` / `uirrelease` /
  `uiscroll DY` - synthetic mouse events replayed into the whole widget
  tree, so real buttons, pills, text inputs, and context menus are clickable
  (use these to test UI controls end to end)
- `key NAME [cmd|ctrl|shift]...` - key press (`Escape`, `Delete`,
  `Backspace`, `Enter`, or a character, e.g. `key f`) replayed into the
  whole widget tree, then to the app's shortcuts when no widget captured it
- `scroll DY` - wheel scroll (zoom)
- `resize W H` - resize the window to W x H logical pixels
- `shot PATH` - write a screenshot as raw RGBA (`u32le width, u32le height,
  pixels`), taken via `iced::window::screenshot`
- `dump` - log pick/selection state (`active_field`, `pick_mode`, selection
  count) at ERROR level
- `meshdump` - log the pickable faces and edges of the current document at
  ERROR level
- `msg NAME` - dispatch an application message by name, e.g. `msg add:sketch`,
  `msg plane:yz`, `msg tool:circle`, `msg value:0.8`, `msg extent:blind`,
  `msg field:edges`, `msg clear:profiles`, `msg finish` (or `msg accept`),
  `msg cancel`, `msg escape`, `msg undo`, `msg redo`, `msg save`, `msg fit`,
  `msg lookat`, `msg view:<front|back|top|bottom|left|right|iso>`.
  `msg cube:<region>` clicks the view cube through real viewport input,
  naming a face, edge or corner by its faces joined with `-` (`front`,
  `top-front`, `top-front-right`). It logs an error when the region faces
  away. `dump` logs the cube's square, the region under the cursor and the
  camera's yaw, pitch and projection. Cube clicks and `msg view:` animate
  the camera for a third of a second, so wait before a `shot`.
  `msg projection` (or key `o`) toggles orthographic and perspective
  projection outside sketch mode.
  `msg add:NAME` takes `sketch`, `extrude`, `fillet`, `chamfer`, `hole`,
  `datum`, `shell`, `revolve`, `sweep`, `loft`, `pattern`, `insert`,
  `joint` and `move`. The Move dialog starts on the picked or only body,
  `msg field:body` then takes the body of the next face clicked, and the
  manipulator or `msg value:x=<mm>` / `msg value:rotate_z=<deg>` place it.
  `msg plane:face` puts the new sketch on the picked face.
  `msg extent:<blind|symmetric|through|toface>` and
  `msg emode:<add|subtract|newbody>` set the Extrude options.
  Design panel (`n` counts steps from the top): `msg row:<n>` selects a row,
  `msg select:<n>` opens its step, `msg edit:<n>` enters its sketch,
  `msg menu:<n>` opens its context menu, `msg rename:<n>`,
  `msg renametext:<text>` and `msg renamecommit` rename it, and
  `msg treekey:<up|down|enter|f2|delete|h>` sends a tree key. `msg delete`
  deletes the selected row. `msg title_menu` opens the document title menu,
  `msg docrename`, `msg docname:<text>` and `msg doccommit` rename the
  document. `msg part:<n>`, `msg parthide:<n>`, `msg partrename:<n>` and
  `msg partmenu:<n>` select, hide or show, rename, or open the menu of the
  n-th part.
  Projects tab: `msg newproject:<collection>` (creates and shows an empty
  project), `msg newdoc` (new design in the shown project, opened in a tab,
  `msg newdoc:<folder>` inside that folder), `msg openproject:<n>` (n-th
  listed project), `msg newfolder:<name>`, `msg expand:<folder>` (toggles a
  folder row), `msg opendoc:<n>` (n-th document of the shown
  project by name), `msg nav:<breadcrumb index>`, `msg home`, `msg tab:<n>`
  (0 is Projects), `msg closetab:<n>`, `msg draft:<text>` and
  `msg submitdraft` for in-place name fields (`_` types a space),
  `msg search:<text>`, `msg searchdown` and `msg searchenter` for the header
  search.
  Sketch: `msg tool:<select|line|rect|circle|arc|trim|project|extend>` picks
  a tool, `msg constraint:<name>` presses a Constrain button (e.g.
  `constraint:parallel`), `msg dim:<n>` opens the n-th dimension's value,
  `msg dimval:<value>` and `msg dimcommit` type and commit it,
  `msg selcon:<n>` selects the n-th constraint and `msg delcon` deletes it.
  Sketches slice the model at their plane (the dialog's Slice checkbox,
  `msg slice` / `msg slice:off`, kept for the session).
  `msg hovercon:<n>` hovers the glyph of the n-th constraint of the
  active sketch, highlighting its geometry like a real hover.
  `msg tool:project` (or key `p`) arms Project: clicking a model edge
  projects it into the active sketch, a planar face all its edge loops. It
  stays armed until Esc.
  `msg field:NAME` and `msg clear:NAME` take the selection field names
  `profiles`, `endface`, `edges`, `faces`, `axis`, `centers`, `base`,
  `features`, `mirror`, `paxis`, `pdir`, `path`, `sections`, `body`, and the
  joint snaps `moving` and `fixed`.
  Joints: `msg add:joint` (or `msg joint`) opens the Joint dialog,
  `msg jtype:<rigid|revolute|slider>` sets the motion, `msg flip` toggles
  Flip, and `msg value:offset=<mm>` / `msg value:angle=<deg>` set the numbers.
  `dump` also logs the snap under the cursor, the joint fields and which
  inserts are grounded.
  Section: `msg section` (or key `v`) opens or closes the Section Analysis
  panel. Closing it keeps the cut (a chip at the top right edits or removes
  it) until `msg section:off`,
  `msg section:<xy|yz|xz>` opens it cut along that origin plane and
  `msg section:pick` picks the plane in the view again. While it is open,
  `msg value:offset=<mm>` sets the offset and `msg flip` hides the other side.
  `msg value:X` types into the draft dialog's first number field,
  `msg value:NAME=X` into the field labelled NAME (e.g. `value:spacing=5`,
  `value:rotate_z=45`, `_` types a space).
  Inserts: `msg add:insert` (or key `i`) opens the document picker,
  `msg insert:<n>` opens it with the n-th document of the project by name
  selected, `msg insertsrc:<n>` inserts that document right away,
  `msg insertbody:<n>:<b>` inserts its b-th body (oldest first), and
  `msg ground` toggles Grounded. `msg move:<n>` opens the placement of the
  n-th insert step, `msg move` (or key `m`) that of the insert a face or edge
  picked in the viewport belongs to. A drafted insert that is not grounded
  shows the manipulator: drag its arrows, rings or center square with
  `move`/`press`/`move`/`release`. `dump` logs each insert's placement and
  world bounds, and the manipulator's handle under the cursor and drag value.
  Value handles: a previewed Extrude (Distance or Symmetric), Revolve,
  Fillet, Chamfer or Shell shows a drag handle on its number (an arrow, or a
  knob on the Revolve arc). `dump` logs its number, value and `grab` point:
  drag it with `move`/`press`/`move`/`release` split over several command
  files. Drags snap to 1 mm or 15 degrees, Shift drags freely.
  `msg raxis:<x|y|z>` sets a Revolve's origin axis.
  `msg exportproject:<n>:<path>` writes a copy of the n-th listed project
  file to `path` without the save dialog.
  Export: `msg export` opens the Export dialog, `msg export:<step|stl|3mf>:<path>`
  writes that file right away with the open dialog's refinement and part.
  Measure: `msg measure` (or key `u`) opens or closes the Measure panel. Its
  picks use `PickMode::Measure`: faces and edges, or a snap point when the
  cursor is within 16 px of it.
  Parameters: `msg addparam:<name>=<expression>` adds a row through the
  panel's own editing (`_` types a space), `msg editparam:<name>` opens a row
  for editing, `msg paramname:<text>`, `msg paramexpr:<text>` and
  `msg paramcommit` type into and save it, `msg delparam:<name>` deletes (or
  asks first when steps use it, `msg confirmdelparam` answers),
  `msg showuses:<name>` highlights the using steps and
  `msg parammenu:<name>` opens the row menu. Number fields take expressions: `msg value:depth*2`,
  `msg dimval:width`, then `key Tab` takes the first completion shown under
  the field. `msg units:<mm|cm|m|in|deg|rad>` sets the document units.
  See `debug_message` in `crates/cadara/src/debug_commands.rs` for the full list

Write commands atomically (write to a temp file, then `mv` onto the command
path), then poll until the file disappears plus ~0.3 s for the tick to apply.

### Typical session

The app starts on the Projects page and autosaves every opened project into
the projects root. Always point `CADARA_PROJECTS_DIR` at a scratch folder so
debug sessions never write into the user's `~/CADara`. `msg save` forces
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

### Viewport interaction semantics

- Camera orbits `camera.target`: shift-drag or right-drag rotates, plain drag
  pans, scroll zooms toward the point under the cursor. Sketch mode rotates
  too, and `Look at` (`msg lookat`) looks straight onto the sketch plane again.
- The view cube sits in the top-right corner below the header. Hovering
  highlights a face, edge or corner, clicking one animates the camera to it
  and frames the scene, dragging it orbits, in sketch mode too. The Home
  button under it animates back to the iso view. Sketch mode shows Look at
  in its place.
- The projection button under the view cube (or `O`) switches between
  perspective and orthographic, remembered per document tab for the
  session. Sketch mode always views its plane orthographically and restores
  the choice when it ends.
- `F` or the Fit button under the view cube frame the scene inside the area
  the floating panels leave free. Leaving a sketch, or closing the dialog of the first
  body, frames the scene automatically.
- Entering a sketch aligns the camera orthographically onto the plane; the
  camera realigns whenever the active sketch's resolved frame changes.
- Picking: faces by ray-triangle, edges win within 12 px of their polyline.
  In a sketch the origin and the X and Y axes (`X_AXIS`, `Y_AXIS`, never
  stored) pick like a point and lines for constraints and dimensions.
  Outside sketch mode, regions of visible sketches are pickable too and win
  over a face they are not behind. The active selection field of a dialog
  sets `PickMode` (`Edges`, `Faces`, `Regions`, ...) to restrict what clicks
  toggle, and a dialog without one sets `Off`.
- Drawing tools infer constraints (`draw_snap`): points, the origin and
  line midpoints snap first, then curves and the axes, then a line's
  direction snaps horizontal, vertical, or parallel or perpendicular to a
  line it starts on. Lines ending on circles and arcs leaving a line end
  tangentially get Tangent. The inferred glyphs follow the cursor.
- New fillets/chamfers start with an empty edge list and stay inert until
  edges are picked (a whole-body default would make every pickable edge
  self-referential).

## Architecture

### Workspace Structure

The project is organized as a Cargo workspace with the following key crates:

- **`cadara`**: Main iced application, integrates all components, runs update loop
- **`opencascade-sys`**: Low-level FFI bindings to OpenCASCADE C++ library
- **`occara`**: High-level safe Rust API wrapping OpenCASCADE for B-Rep operations
  - `geom` module: Points, Vectors, Directions, Surfaces, Curves
  - `shape` module: Edges, Wires, Faces, Solids, boolean operations (fuse, fillet, extrude, shell, etc.)
- **`computegraph`**: Core computation DAG framework with caching (powers viewport)
- **`viewport`**: Rendering and scene graph system using plugins and compute graphs
- **`module`**: Module system trait definitions for document data sections and transactions
- **`project`**: Project, document, and data management with change tracking and undo/redo
- **`workspace`**: Workspace trait defining tools and viewport plugins
- **`modeling-module`**: Concrete module implementation for parametric modeling features
- **`modeling-workspace`**: Concrete workspace for part modeling
- **`icara`**: Widget library and design language of the UI (light paper theme,
  outlined floating panels, serif headings, pill/tab/segment buttons). The look
  follows `docs/mockups/*.png`; new UI goes through `icara` styles, not ad-hoc
  iced styling
- **`sketch-solver`**: Levenberg-Marquardt constraint solver for 2D sketches

### Core Architectural Concepts

#### ComputeGraph System

The `computegraph` crate provides a DAG-based computation framework that:
- Executes nodes in dependency order with automatic parallelization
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

Workspaces define how users interact with data in the application:
- **Purpose**: To "open" and work with specific types of data
- **Tools**: Provide operations that modify data (e.g., sketch tools, extrusion tools)
- **Viewport Plugins**: Define how the UI should look and how data is visualized
- **Association**: Each workspace is associated with specific module types
- Example: `ModelingWorkspace` provides tools for parametric modeling and viewport plugins for 3D visualization

#### Project System

The `project` crate provides comprehensive project management with version control:
- **Project**: Root container storing complete change history in a chronological log
- **ProjectView**: Read-only snapshot created by replaying the log
- **ChangeBuilder**: Records atomic change sets to be applied to the project
- **Documents**: Contain data sections organized hierarchically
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

### Working with OpenCASCADE

- occara is incomplete - add functionality incrementally as needed
- Exceptions must never be thrown since WASM doesn't support them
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
4. Register plugin in workspace's `viewport_plugins()` method
5. See `crates/modeling-workspace/src/viewport.rs` for complete example

### UI Development

- `App::view()` (`crates/cadara/src/lib.rs`) is an `iced::widget::stack`: the
  fullscreen viewport shader sits at the bottom, floating layers above it
  (header with tab bar and toolbar groups, the `Design` tree panel, the
  per-step parameter dialog). The stack delivers events topmost-first and
  stops on capture, so buttons never leak clicks into the viewport.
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
