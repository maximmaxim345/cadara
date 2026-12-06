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

### Viewport interaction semantics

- One recognizer (`viewport/gesture.rs`) turns mouse, touch and touchpad
  input into gestures, and the viewport and the view cube read only those.
  A press drags past 4 px with a mouse, 10 px with a finger, shorter is a
  click or tap. Mouse: left drag pans (on a handle, sketch point or sketch
  curve it drags that), right drag or shift + left drag orbits (also from a
  sketch curve), middle drag pans, the wheel zooms toward the point under
  the cursor, a right click without travel opens the pick list. Touchpad: two-finger swipes pan, shift +
  swipe orbits, pinch zooms (the browser sends it as a ctrl + pixel scroll).
  Pixel deltas arrive in physical pixels and move by logical ones. Pixel
  scrolls read as a mouse wheel (zoom) until a plain one moves along both
  axes at once, which a shifted or tilted wheel never does, then as a
  touchpad, unless the Scroll input setting says otherwise. A wheel pixel
  scroll (not a pinch) that would zoom past a wheel line zooms by whole
  lines instead, one per 100 px, since a browser sends a wheel notch, or
  several merged, as one large pixel scroll. Touch: one
  finger pans, two fingers orbit with their midpoint
  (`navigation::touch_orbit_rate`, half the view's shorter side turns half
  a turn, so a phone and a tablet feel the same), zoom with their distance
  and roll the view about their midpoint with their twist (8 px, 4 % and
  7 degree dead zones), a third finger cancels and restores the camera. An
  orbit turns as the view looked before its roll, and a view cube click,
  `msg view:` and a sketch aligning end the roll. Two fingers lifting
  within 0.5 s without orbit, zoom or roll undo,
  and a notice at the bottom names what the undo took back (`Workspace::undo`
  names it). A second finger during a one-finger drag drops what the drag
  drew or moved (`GestureKind::DragCancel`) and the two fingers take over.
  In sketch mode with a drawing tool one finger draws and two fingers pan,
  and while a finger drags the point being placed sits 40 px above it with
  a line down to it, while the press of a drag that starts a shape places
  its first point where the finger lands, like a tap. The points a shape placed so far show as dots until
  it is drawn (`ToolState::pending`). A finger down shows the hover a
  mouse would, grabs a handle within 22 px, and a tap on a handle clicks
  what lies under it.
  Floating panels take finger presses like mouse presses (`icara::shield`).
  Orbiting turns
  as if grabbing the model (dragging down shows more of the top, like the
  view cube) around a pivot taken where it starts (`navigation::pivot_at`):
  the model point under the pointer, unless it lies deeper than the middle
  (the center of the box around the model vertices in view), else that
  middle, else `camera.target`. Only a grabbed pivot shows a filled dot,
  until 300 ms after the orbit ends. The orbit keeps the pivot in place on
  screen and puts the target on the view axis at the pivot's depth. Sketch
  mode rotates too, and `Look at` (`msg lookat`) looks straight onto the
  sketch plane again. When the camera moves under a resting mouse (a
  framing, Fit, a view cube turn, a sketch aligning, a wheel zoom) the
  hover is computed again where the pointer rests, once per camera change
  and not while a button is down (`hover_camera`), and so it is when a
  menu or panel over the resting mouse goes away.
- Box selection (`viewport/box_select.rs`, `docs/specs/ux-core.md`
  section 1.7): a press on empty space (nothing a click picks, no handle,
  not the view cube) held in place for 0.4 s (`gesture::BOX_HOLD`) shows a
  dashed square with a ring that fills (from 0.1 s in, so a click shows
  none), and a drag from there draws a box, while travel before the ring
  fills pans. Cmd drag (Ctrl off macOS) from empty space draws one without
  the hold, and while a field taking several picks picks, from anywhere
  but a handle or the view cube, and `Box select` in the Select button's
  menu (`AnalysisMessage::BoxSelect`, `msg boxselect`,
  `ModelingViewportState::box_next`) disarms the armed tool like Select and
  makes the next drag draw one from wherever it starts, also on a curve, a
  handle or a part, then Select returns. Arming a sketch tool or opening
  Measure, Section, the Insert picker or a dialog drops it. Dragged right it
  has a solid `ACCENT` outline and takes what lies fully inside it, dragged
  left a dashed `SUCCESS` one and also takes what it crosses, faces and
  edges only where the view shows them (a depth grid of the view taken when
  the box starts), and what it takes draws hovered while it drags. The
  release replaces the selection, Shift adds, a pick field always adds (the
  sketch pattern dialog's Curves field passes over what it can't copy), and
  a release of the held press in place keeps the selection. It takes points
  and curves without the origin and axes in sketch mode, only with Select
  armed, faces and edges in a Part, whole parts in an Assembly
  (`selected_parts`), and the picks of a field taking several (edges, faces,
  regions, curves, sketch points, for Profiles planar faces and regions),
  none while Plane, Axis, Snaps, Measure, Calibrate or a field taking one
  pick (`PickField::takes_one`, `single_pick`) picks. Esc or a second
  finger cancels it, and it counts as a drag (`dragging`).
- A double click or double tap within 300 ms and 10 px on empty space
  fits the scene. On a face it opens the step that made the face, on a
  sketch region or curve that sketch, like a double click on its Design
  tree row (`ModelingViewportState::open_step`), and the second click
  leaves the selection as the first made it. In sketch mode and while a
  field picks it is two clicks, except that with Select a double click on
  a polygon, a fillet or chamfer, or a pattern's or offset's copies or the
  sources only it copies opens its dialog (`ModelingViewportState::open_shape`).
- The view cube sits in the top-right corner below the header. Hovering
  highlights a face, edge or corner, clicking one animates the camera to it
  and frames the scene, dragging it orbits, in sketch mode too, and a
  finger taps and drags it the same way. Only the cube's own shape takes
  the pointer, the rest of its square passes to the view. A face click (or `msg view:` with
  a face) ends orthographic, and the first orbit after it returns to the
  chosen projection. Edge and corner clicks end in the chosen projection.
  The `View ▾` button under it opens a menu: Home view (animates back to
  the iso view, Look at sketch in its place in sketch mode), Fit,
  Perspective and Orthographic, Top, Front, Right and Iso, and the Scroll
  input choices (Automatic, Mouse wheel, Touchpad), saved for the user in
  the library state and applied to every tab.
- Perspective and Orthographic in the `View ▾` menu (or `O`) switch the
  projection, remembered per document tab for the session. The menu checks
  the projection on screen, and picking one after a face click makes it
  the choice. Sketch mode always views its plane orthographically, leaves
  them out of the menu and restores the choice when it ends.
- An open step dialog survives closing its tab and quitting: its draft is
  kept in the project's `draft.recovery` and reopens silently with its
  dialog, and the document shows a pencil mark in the tab bar and on the
  Projects page, its project card too. Only Accept (Finish for a sketch) or
  Cancel end a draft. While a shown draft waits for its first drawn build,
  `draft.opening` names it. When that build crashed the app, the next open
  shows that draft with the preview off and a note until a value changes, an
  undo or redo, or Accept.
- Leaving a document tab (switching, closing it, quitting) saves its camera
  and chosen projection for the user, outside undo, in sketch mode the view
  from before the sketch, with the size of the view. A view cube face view
  is saved as one (`SavedView::face_view`) and opens orthographic until the
  next orbit. Opening the document again shows that view instead of
  framing the first body, zoomed out in a
  view of a narrower shape until it shows as much across as it did, never
  in (`ModelingViewportState::restore_view`). In a narrower or shorter view
  a scene larger than the view (a close-up) stays as it shows, any other
  reaching under a panel, the suggestion bar or out of the view is
  panned into the area the panels and the suggestion bar leave free, or
  framed there when it doesn't fit at that zoom (`view_frame::restore_view`).
  Until the user moves the camera or another framing does, leaving the tab
  keeps the saved view and its size.
- `F` or Fit in the `View ▾` menu frame the scene inside the area
  the floating panels leave free, beside the view cube or, when that
  leaves more (a window held upright), below it and its `View ▾`
  button (`view_frame::column_insets`). Leaving a sketch turns back to the view
  from before it (also for a sketch reopened after a relaunch) and frames
  the scene. A face view comes back orthographic until the next orbit, like
  after a face click. Closing the dialog of the first body frames the scene
  automatically.
- A dialog that opens (a step's, the sketch's or its pattern's, Section,
  Insert, Move, Joint) frames the scene once its size is known, animated
  and keeping the view direction, when what the view draws reaches under
  the header, the left column, the dialog or the view cube at their
  measured sizes (`view_frame::covers`, `navigation::fit_if_covered`).
  When the user zoomed since the last automatic framing, it only pans the
  scene into the free area at that zoom, unless the scene reaches behind
  the camera or past its far plane. A press or wheel scroll drops the
  framing, a camera turn postpones it until the turn ends, and preview
  rebuilds never frame. A pick that changes a complete sketch pattern,
  and the release of the sketch Offset handle, frame the same way when its copies reach under a panel, the suggestion
  bar or out of the view, zooming out when they don't fit at the user's
  zoom (`PartWorkspace::request_sketch_fit`). The free area of an open
  dialog is beside or below the view cube and its `View` button, whichever
  shows the scene largest next to the dialog, judged by the shape of the
  box around it seen from the camera's direction
  (`view_frame::dialog_insets`). A Joint draft that gets both snaps moves
  the view only when the moved part reaches under a panel or out of the
  view: it pans the scene into the free area when it fits there, frames
  it at a zoom framing chose, else pans the moved part in, and keeps a
  close-up the moved part doesn't fit (`view_frame::request_moved_fit`).
  An Assembly undo or redo that puts parts elsewhere moves the view the
  same way for those parts, the suggestion bar counted, once they build
  (`AssemblyWorkspace::history_fit`).
  A dialog that closes
  (`view_frame::DialogFrame`) pans the scene out from under the panels
  and the suggestion bar coming back (`view_frame::idle_covers`) at the
  zoom it has, zooming out only when the scene is too large for the free
  area at a zoom framing chose and never in (`FitIfCovered::pan_first`).
- Entering a sketch aligns the camera orthographically onto the plane and
  frames the scene into the free area once the sketch dialog has its size,
  the dimension values the user placed counted with the sketch's curves
  (`SceneBoundsNode`), so a reopened sketch shows them clear of the
  suggestion bar. An empty sketch puts its origin at the center of the free area, which in
  sketch mode also leaves out the suggestion bar, at 4 px per mm, held
  between 100 mm and 200 mm across the free area's shorter side. The camera realigns
  whenever the active sketch's resolved frame changes. Once a typed
  dimension, or a shape placed with typed sizes, shows, the view zooms out
  (animated) when the curves it changed or added leave the free area, until
  they fit, holding the shape's fixed point still: the first point of a
  typed shape, else the changed point that moved least. It zooms about the
  free area's center instead when that point lies near or outside the free
  area's edge, so that holding it would zoom out more than 1.5 times as far
  (`sketch_follow.rs`). It
  never zooms in and never moves for a change that stays in the free area,
  and a parameter never moves the camera. A press or wheel scroll before
  the change shows, or 1 s without it, drops the wait.
- Sketch frames follow the standard views: X is the screen right and Y the
  screen up of the view facing the sketch (XY opens as TOP, XZ as FRONT, YZ
  and a +X face as RIGHT). Faces facing straight up or down keep world X as
  the sketch X. Plane normals point at that view, so the XZ normal is -Y.
  Only exactly horizontal faces keep world X, nearly horizontal ones follow
  the side face rule and jump like the camera does (accepted for 0.1).
  A plane, face extrude or joint snap picked on a flat face reads its
  normal out of the material, also on revolved, mirrored and chamfered
  faces whose plane axis points in. One saved before keeps the axis it read
  until the face is picked again (`PlaneFrame::oriented`,
  `Extrude::faces_oriented`, `Snap::oriented`).
- The Plane field of Datum, Mirror and Image picks like the sketch plane
  picker: the origin planes show and sit as XY, XZ and YZ buttons under the
  field (the Sketch dialog has none, its origin planes pick in the view),
  datum planes and flat faces pick too, the
  plane under the cursor names itself and the held plane is tinted. A face
  under the cursor wins over the origin planes, which pick only where no
  face is hit and reach a quarter past a model around their middle
  (`plane_pick::origin_quads`) so their rims pick beside it. A datum
  competes by depth with faces and with an origin plane parallel to it (the
  datum on a tie), wins over an origin plane crossing it, and the pick list
  offers every plane under the cursor. Hidden datums never pick in the
  view, while their Design tree rows do. One pick fills the field and ends picking. A new Datum or Image opens
  picking its plane unless the selection filled it. A selected Datum row in
  the Design tree is the plane a new Sketch, Datum or Image takes, and its
  suggestion bar starts with Sketch on it. While a plane picks, a click on
  a Datum row picks that datum (`PartWorkspace::picks_plane_row`).
- The Axis field of Revolve and Pattern (Direction for a linear one) takes a
  sketch line (construction lines too), a straight or circular edge, a face
  (a flat face's normal through its center, a cylinder's or cone's axis), a
  datum plane's normal or an origin axis, which show in the view while it
  picks and sit as X, Y and Z buttons under it. The axis under the cursor
  names itself, one pick fills the field and ends picking, and Flip runs the
  axis the other way until another axis is picked. While the dialog is open
  its axis draws as a dashed line with an arrow where it points.
- The End face field of a To face Extrude takes flat faces only, and a
  click on a curved face says so in a notice.
- The End face field of a To face Extrude and the Body field of Move
  (`PickField::takes_one`) end picking once a pick fills them, also a pick
  of what they hold, like Plane and Axis, so the preview their picking
  hides shows again. A draft undo or redo that empties such a field picks
  into it again, one that fills it ends picking.
- The Path field of Sweep takes the tangent chain of the curve clicked
  (`Sketch::tangent_chain`): the drawn lines and arcs joined end to end
  without a corner, up to a corner, a branch or where the chain closes, like
  Fusion's chain selection. A click on a curve of the picked chain drops it.
  Unchecking `Chain selection` under the field (saved with the step) makes
  a click pick or drop just that curve, in any order, and a click on a
  curve of another sketch starts the path over. Either way the path must
  join end to end into one path without a corner, also where a chain's two
  ends meet (`Sketch::joined_path`, the kernel sweep keeps the profile flat
  past a corner), or the sweep fails naming the gap or the corner. A sweep
  that intersects itself or has no volume fails, naming the cause. A path
  that stays off the profile's plane (`misses_plane` in `walk/sweep.rs`)
  still builds along a moved copy of it, like Fusion, and warns with Pick
  again on Path.
- Hole (`docs/specs/hole.md`, no key since H shows and hides tree rows)
  places one hole by a face click, which ends Centers picking, or one per
  sketch point clicked (`Hole::points`), following the points. A circular
  edge selected before it opens places the hole at its center, selected
  sketch circles and arcs at theirs, and the suggestion bar offers it for
  one circular edge. A face hole's References field takes up to two
  straight edges with a "From edge" distance each (`held_center`), picked
  with the preview on and on the model before the hole like Fillet's
  Edges, and while the dialog is open they draw picked with a line from
  each to the center (`ModelingViewportState::held_edges`, `guide_lines`).
  A deleted sketch point loses only its hole, with a warning. Switching
  Type, Extent or Tip away and back keeps what the draft held
  (`PartWorkspace::drafted_before`). Simple,
  Counterbore and Countersink, Distance, To face (each hole ends flat on
  the plane of one flat face, picked in the End face field like Extrude's)
  or All, a Flat or Angle tip (118 degrees to start) for Distance, and
  Flip, which drills along the face normal instead of into it
  (`Hole::drill`). A hole saved without `drill` builds as it was saved and
  opens drilled when edited (`Hole::drilled`). A click on its own face
  makes a hole saved before on a revolved or mirrored face drill into
  the body (`Hole::orient`). Every wall and floor is
  named by its hole and section (`NameTag::HoleWall`, `NameTag::HoleFloor`,
  `hole_section`). Its handle and value box sit on the number that takes
  typing (`ToolPreview::number_handles`,
  `ModelingViewportState::handle_number`), also while the hole fails on
  its sizes, but not while Centers picks, the angles have none.
- A sketch on a model face has its origin at the world origin projected onto
  the face. Datums and images on a face center on the face, a hole on the
  click that places it.
- The Sketch dialog's Offset moves the sketch along the normal of any plane
  it sits on (origin plane, datum or face), stored as
  `SketchPlane::Offset` around that plane. Picking another plane keeps the
  offset, a face plane keeps it when a rebuild moves the face, and it has no
  drag handle.
- Picking: faces by ray-triangle, edges win within 12 px of their polyline
  (20 px under touch density, which also grabs handles from 22 px).
  On the face under the cursor the zone shrinks to a quarter of the face's
  width when that is less, the width taken from its edge nearest the cursor
  to the nearer of its own edges on the other side within the zone and the
  nearest visible point of its boundary straight across the cursor (the
  same edge on a round face, the other rim on a ring). So
  the face wins in the middle half of a face up to four times the edge zone
  wide, and an edge keeps its whole zone on the side of a wider face or
  empty space. Of edges
  drawn over each other (a hole's rims seen straight on) the one nearest
  the camera picks. While a
  plane cuts, edges whose faces all turn away from the camera lie behind
  the cap: they neither draw nor pick. Seams (where a cylinder or revolved
  face meets itself) are never drawn or picked. A mouse over a floating
  panel hovers nothing behind it, while drawing tools hold their shape still.
  In a sketch the origin and the X and Y axes (`X_AXIS`, `Y_AXIS`, never
  stored) pick like a point and lines for constraints and dimensions. The
  origin takes a click within 10 px over a curve or a farther point, but
  not over the rim of a circle or arc centered on it. An axis takes it
  where no sketch point or curve lies within its snap radius, so an edge
  crossing an axis takes the click. While a dimension waits for its
  placement an axis takes the click only within 2 px (10 px for a finger,
  a mouse keeps 2 px under touch density) and when the dimension it makes
  takes freedom (`constrain::placing_pick`), else the click places it. A
  curve or point under a placing click joins the picks only when the
  dimension it makes is complete, else the click places it, also on a
  picked curve.
  Dimension and the Constrain tools pick model vertices and edges in the
  snap zones of drawing (`constrain::model_pick`), after the sketch's own
  geometry and the origin and before the axes, only those the armed
  constraint takes, and like an axis only within that distance of a
  placing click and when the dimension constrains. They hover and draw
  like projected geometry. The constraint stores what it uses as a
  projection in its undo step (`ModelingViewportState::model_picks`), and
  a hover, Esc or a cancelled dimension store nothing. Select picks no
  model geometry. A drawn curve wins over a projected one under it (within
  0.5 px of as near, `sketch_mode::snap`) for Select, the Constrain tools
  and the pattern dialog, and the rim of a circle or arc wins over its
  center (any center point on that spot, also the origin) where the cursor
  is nearer the rim and more than 5 px from the center (8 px for a finger),
  so the end arc of a small slot still takes a click and the center dot
  always takes its own.
  A pick stands for one face or edge: the pieces a later step splits one
  into share its name, and a click selects and highlights only the piece
  it hit (`ModelingViewportState::pick_is`, name and fingerprint), so a
  click on another piece adds it. Hover lights only the piece under the
  cursor too.
  Outside sketch mode, regions and curves of visible sketches are pickable
  too, a curve within 5 px wins over the region it bounds, and the nearest
  one under the cursor wins over a face it is not behind. A
  sketch that sees through the model (`ModelingViewportState::sees_through`)
  wins over every face: selecting its Design tree row selects it in the
  view (`selected_sketch`) until a face or edge click, a click on nothing or
  Esc, and every shown sketch does while a field picks regions, curves, axes or
  sketch points. Such a sketch draws its curves, and every region when
  selected, faded where the model hides them. The active selection field of a dialog
  sets `PickMode` (`Edges`, `Faces`, `Regions`, ...) to restrict what clicks
  toggle, and a dialog without one sets `Off`. While `Edges` picks the
  nearest edge within the edge zone wins, a face standing for its edges
  only where no edge is near or from the pick list, and while `Faces` picks the face under the
  cursor wins also inside its edges' zones, so both rims and the face of a
  ring under 1 mm wide take clicks. In plain selection the
  Design tree shows the steps that made the picked faces, edges, regions
  and curves selected, and the Parts panel their bodies.
- Overlapping picks: a long press, held in place for 0.5 s
  (`gesture::LONG_PRESS`) off a drag handle, or a right click opens the pick list when more
  than one thing the pick mode takes lies under it: the edges near the
  cursor, the face in front (in an Edges field standing for its edges)
  and in plain selection its body, regions and
  curves of shown sketches and, while a Plane field picks, every plane.
  Hovering an entry shows it in the view, choosing it picks it like a
  click (the body entry selects its Parts row), and the release of the
  held press picks the entry it lands on, like Fusion, else nothing.
  Entries that would read alike are numbered in list order ("Edge 2 of
  Extrude 1"). A finger's list opens 56 px above the finger (else below,
  right or left of it), a mouse's beside the cursor.
  Sketch mode has no pick list.
- A sketch hides once a built step builds from its regions or curves
  (Extrude, Revolve, Sweep profile and path, Loft sections), like in Fusion.
  Its eye shows it again and that choice sticks, also when another step
  uses it later. Hiding it again returns it to that default. A step dialog
  shows the sketches it reads while it is open without opening their eye,
  and rolling back above the
  using step shows the sketch. What the user showed or hid (steps, parts,
  assembly instances) is saved per user in the document's
  `PersistentUserData`, outside undo like the camera, and copied into the
  session (`SessionData::step_visibility`, `hidden_parts`,
  `AssemblySession::hidden`) when the document opens.
- Suppress and Unsuppress in a step row's menu (`StepMessage::Suppress`,
  `ModelingTransaction::Suppress`, `Step::suppressed`) are one undo step
  each, saved with the design. The walk skips a suppressed step, so later
  steps reading it fail as after a Delete, their error naming it
  (`StepError::suppressed`, "Sketch 1 is suppressed."), and build again on
  Unsuppress. Its row stays in place grey and struck through, without eye.
  A suppressed sketch draws nothing, a new step never binds to it and Finish
  and extrude leaves it out. A sketch only suppressed steps build from shows
  and a new Extrude, Revolve or Sweep picks its only region (`seed_only_region`).
  A new step never reuses a suppressed body's part number. A new Extrude's
  mode leaves suppressed bodies out (`Draft::body_before`), an edited one
  counts them. The Delete prompt leaves suppressed users out. Editing a
  suppressed step builds its draft as if it were not suppressed, and Accept
  keeps it suppressed. Like Delete it is refused while a draft is open.
- Reference images never take viewport clicks, picks pass through to the
  faces and regions behind them. While a drafted image calibrates
  (`PickMode::Calibrate`), clicks land on its plane and its manipulator hides.
- `Select` (`toolbar::select_tool`) leads the Draw group, the Create
  group of a Part and the Assemble group of an Assembly, with a menu
  holding `Select` and `Box select` (checked while the next drag draws a
  box), which the tool gallery shows as two tiles. It draws pressed while no
  tool is armed (outside a sketch: no Measure, Section panel or Insert
  picker open), and a press disarms the armed tool: the sketch tool, else
  Measure, the Section panel (one holding changes stays open and says so
  like Esc) and the Insert picker. An open dialog greys it like the other
  tools. An armed tool's button (and gallery tile) draws filled in `ACCENT`
  with a white glyph and label, a pressed one (Select, the Construction and
  Ground toggles) grey, and Constrain buttons carry no mark for the
  selection. A second press on a sketch tool's button within 300 ms
  (`gesture::DOUBLE_TAP`), a double click or double tap, locks the tool
  (`PartWorkspace::press_tool`): its button draws armed with a lock mark,
  and a tool that acts once (a drawing tool, a Constrain tool) stays armed
  after each shape or constraint until Done, Esc, Select or another tool.
- Rect, Circle, Arc and Polygon are split buttons (`part/draw_tools.rs`): the `▾`
  lists their variants (`docs/specs/sketch.md` section 8, drawn in
  `sketch_mode/variants.rs`), a pick arms one and makes it the button's
  variant for its press and key, remembered per user in the library state.
  The pinned Draw group keeps the `▾` in the Compact and Phone scrolling
  toolbar, and the tool gallery shows a tile per variant, whose label wraps
  onto the line a greyed tile keeps for its reason. Slot has its own
  button and no key, Polygon sits after it and has no key either. Each
  variant draws one shape and hands back to Select.
- The 2-point and center rectangle, the center circle and both polygons
  show their sizes while the shape follows the cursor (`ToolState::sizes`,
  `docs/specs/sketch.md` section 9): grey rulers with value pills (width
  and height, diameter, a polygon's diameter and `Sides 6` without unit
  or ruler)
  on the rectangle's sides away from the cursor, each pill at the first
  spot along and across its side, inside the shape last, clear of the other
  pill, the panels, the suggestion bar and the view's edge
  (`dimension_layout::ruler_spots`, sized for touch density). While both
  sides of a rectangle are shorter on screen than a pill (`dimension_layout::joined`)
  one joined pill "3 x 2 mm" sits diagonally beside the first point away
  from the cursor (`dimension_layout::joined_spot`), each number its own
  field, without rulers. Pills never wrap: one reaching past the right
  edge sits against it. The diameter sits outside the circle on the side away
  from the cursor and holds that side once the radius reaches 10 px
  (`ToolState::size_side`), taking another only while a panel covers it. A digit nothing takes types into the first size
  (`part/draw_size.rs`), outlined in `ACCENT`, Tab moves typing to the
  next, a click or tap on a pill types into it (on-screen keyboard through
  `icara::system_keyboard`), and the shape holds still while the mouse is
  over a pill or a panel (`pointer_free`). A typed size holds on the side
  of the first point the cursor is on, the second click then snaps
  nothing (`ToolState::typed`) and the camera stays still until the shape
  is placed, with the field kept inside the view. Text a size does
  not take holds it at 0.
  Enter or a click places the shape with a driving dimension per typed
  size in its undo step, but while a size reads 0 a click places nothing
  and Enter moves typing to that size, and invalid text shows its hint on
  Enter or a click. Esc puts the size typed into back to live, else every
  held size, else ends the tool.
- Drawing tools infer constraints (`viewport/inference.rs`): the nearest
  point or the origin snaps first, then line midpoints, then the other end
  of a line it ends mirrored in the X or Y axis (Symmetric), then model
  vertices, then midpoints of straight model edges, then curves, model
  edges and the axes, then a line's direction
  snaps horizontal, vertical, or parallel or
  perpendicular to a line it starts on (at its end, on its body or its
  midpoint). A direction the cursor is more than 1 px closer to than a curve
  or axis wins over it. Lines ending on circles and arcs starting or ending
  on a line's end or body along it get Tangent, and a circle's rim click or
  an arc's third click on a point passes through it (Point on curve of that
  point, never its own center). The Circle rim click, the last click of a
  2-point or 3-point circle and a 3-point arc's third click on a line, circle or arc where
  the two touch within the tangent zone (8 degrees at the click, judged at
  the smaller radius, at most 10 px) add Tangent with it (`rim_tangent`),
  and a 3-point arc's start or end click or a center arc's start click on
  another arc's end, leaving along that arc, adds Tangent with it
  (`end_tangent`). A center arc's end click within a curve's or an axis's
  snap zone of where its circle crosses it ends there, on it (Point on
  curve). Sketch axes and projected edges get no such Tangent. The glyph names what is stored: Point on curve for a curve or
  axis, Coincident only for point on point. Only constraints that take
  freedom from the geometry they touch are inferred, so a direction the
  sketch already defines or contradicts adds nothing, and a refused target
  gives way to the next one in range. Model vertices and edges
  (`BuiltModel::projectable`, the one nearest the sketch plane where they
  overlap, `ModelSnaps`) that lie on the sketch plane or that the view
  shows at the cursor, not hidden behind a face or the slice, snap in the same zones in drawing and point drags,
  and a committed constraint on one stores just that vertex or edge as a
  projection (`SketchEntity::Projected`) in its undo step, linked to the
  model and fixed like the Project tool's. Projections meeting at a model
  vertex share one point: an edge end takes the point a projected vertex or
  edge already puts there, unless a constraint or pattern holds its own
  (`resolve_projected_edges`). Deleting the shared point deletes only the
  projection it came with (`delete_changes`). An edge projects as the line,
  circle or arc its projection is, whatever curve OCCT stores (a fillet's
  spline rim, a circle seen side on), recognized from points sampled along
  it (`walk::sketch::recognize`). One projecting to another curve neither
  snaps nor projects, and the Project tool names why in a notice. Hover and a snap a drag lets go of store
  nothing. Hover computes the click's changes
  (`ToolOutput::inferred` names the inferred ones), its glyphs follow the
  cursor and the click commits exactly those. Inferred constraints are
  automatic (`Sketch::automatic`, with the reference that snapped), the
  shape's own (a Rectangle's sides), the Constrain tools and dimensions are
  user constraints. Applying an automatic constraint again with its
  Constrain tool keeps it ("Horizontal kept"), as does applying one that
  automatic constraints only imply (a Symmetric of the other corner pair
  keeps the snapped one, `sketch_solve::implying_automatic`), the notice
  naming what it kept ("Horizontal kept" after Parallel on two lines held
  by automatic Horizontals), and clicking its glyph
  selects it with Keep and Remove beside it. Its glyph draws grey until
  kept, an automatic Coincident shows one too, and hovering or selecting a
  curve shows the automatic glyphs on its ends. Holding Cmd (Ctrl off
  macOS) while drawing or dragging turns snapping off, as does unchecking
  "Snap and add constraints" in the sketch dialog.
- A point drag (`viewport/point_drag.rs`) runs the same inference, never
  onto its own lines or pattern relatives, and holds what it snaps to
  tentatively: the point lands on the target, the target holds still and
  the glyphs ride beside the cursor. Snaps catch in drawing's zones (10 px
  points, 6 px curves and axes, 3 degrees directions and 8 degrees tangents
  judged by angle at the cursor, so at every line length and zoom, and at
  most 10 px off it), all kept in `inference.rs`, and a snap is held only
  while it pulls the point no farther off the cursor than its zone. A point
  snap wins over a held direction and over the curve or axis the point
  rides. The solve (`solve_drag`) moves only the geometry the point
  connects to, and the point stops where the constraints let it get
  closest to the cursor, so pulling against them slides. Snaps and breaks
  are judged with the far ends of the point's lines held still where an
  automatic constraint sets the line's direction, so a free line with an
  automatic Horizontal doesn't just move along, and with the line or curve
  an automatic Parallel, Perpendicular or Tangent sets it against, so a
  pulled Perpendicular breaks instead of turning the other line. An arc
  through the point keeps its other end. Lines held by user
  constraints keep their far ends free, so a rectangle corner snaps onto a
  point and the rectangle resizes. Past a 2 px gap a dashed tether runs to
  the cursor and the automatic constraint holding the point shows its
  glyph in accent above it. A snap lets go once the cursor leaves its zone
  by `HOLD_MARGIN_PX` (3 px, for directions and tangents 1 degree but at
  least 3 px and at most 13 px), and a stored automatic constraint on the
  point, its lines or their other ends breaks once the gap passes the same
  hold (a rectangle drawn from the origin lets go of it when a corner is
  pulled 13 px sideways). A Tangent that touches only because the point
  lies on its curve breaks or lets go with that Point on curve or
  Coincident. A Tangent of a line and an arc both ending at the point
  breaks once the line to the cursor turns past its hold off the arc's
  direction there, since the arc turns along and never holds the point
  back. A center never snaps onto its own rim. When no single automatic constraint halves the gap but all
  of them together do, the one that shrinks it most breaks first, so a
  corner held by automatic Horizontal and Vertical leaves its far ends.
  User constraints never break: the far ends then follow. A broken snap
  snaps again only after the cursor left its catch zone, at once when it
  was let go of outside it. Automatic attachments (Coincident, Point on
  curve, Midpoint, Tangent) carry one way: what snapped follows what it
  snapped onto, never back, down chains (a circle whose center snapped
  onto a free square's edge slides along it and the square stays, dragging
  the square carries the circle and a line end on its rim). Only a drag
  of a circle's or arc's center or rim turns attachments around: when the
  automatic Point on curve of points on its rim alone pin the center (the
  radius for a rim drag) and those points' geometry moves freely (for a
  rim drag, follows a new radius), the drag carries that geometry instead
  (`sketch_solve::turned`, `sketch_solve::rim_turned`), so a 3-point
  circle drawn through a free triangle's corners carries the triangle when
  its center is dragged and deforms it, the corners staying on the rim,
  when its rim is, like Fusion. A rim drag of such a circle whose radius
  the constraints hold moves it and carries the triangle along, and one
  through a triangle with dimensioned sides breaks one Point on curve past
  its hold. The carried geometry takes no snaps, and every other automatic
  attachment still breaks when pulled.
  An automatic Symmetric moves the point with the end it mirrors, which a
  drag of the point holds still, so it breaks past its hold. `solve_drag`
  holds still what the dragged group follows and solves what it carries
  after it, level by level with radii kept (a circle drawn through
  points it follows resizes), and breaks at once the
  attachments of what can't follow (`DragSolve::stuck`). A carried line
  keeps the ends no attachment moves still where an automatic direction
  sets it, and that direction breaks once the line can't follow with it.
  What moved only
  through a breaking constraint returns to where the drag found it. With
  snapping off the drag carries nothing and release deletes the
  attachments it moved more than 2 px apart. Release adds as automatic
  constraints only the snaps whose catch zone the cursor is in and that
  held for `SNAP_SETTLE` (120 ms), in the drag's one undo step, and the
  point lands where the solve puts it without the others, a solve that
  never adds a snap. In the hold margin and before it settles the glyph of
  a snap a release drops draws grey (`PointDrag::dropping`). Esc cancels
  the drag.
- A curve drag (`viewport/curve_drag.rs`), a press on a line, circle or
  arc away from its points, snaps nothing, like Fusion. A line moves by the
  cursor's travel (both ends pulled), a rim changes the radius (a rim point
  pulled, the center and the arc ends faintly kept where the constraints
  leave them free, `solve_curve_drag`), so a rectangle side resizes the
  rectangle, and a circle or arc whose radius the constraints hold moves
  by the cursor's travel instead. It breaks, carries, lets go
  with Cmd, cancels on Esc and commits one undo step like a point drag,
  and tethers each pulled end held back, the holding glyph at the end
  farthest back. Projected edges, pattern copies and fixed curves don't
  drag.
- Dimension values place themselves (`dimension_layout::layout`), and
  after them the distance values of the sketch's offsets: each
  takes the first of a few spots, in constraint order, whose pill overlaps no
  other value and no curve, and never one under a floating panel, the
  suggestion bar or outside the view when another spot is clear of them.
  Without a clear spot it crosses a curve before it covers another value,
  and values left on another value take their spots first in a second try.
  The value of a length's ruler or of a new length being typed takes the
  other side of its span when its usual spot lies there, and moves out
  until its pill, at the size it draws, clears the span by a curve's pick
  distance, so the second click of a double click on a steep line never
  lands on it
  (`dimension_layout::ruler_spot`). A value keeps its spot
  while the view moves, until a panel, another value or a curve covers it
  or it reaches the view's edge (`ModelingViewportState::dimension_spots`). The creation click of a length
  only picks the side and distance of its line, and its value slides along
  that line, at least three pill widths, so a short length's value moves
  clear of its neighbours with its line run on to it. Constraint glyphs and the tip of what the next drawing click
  adds step away from the pills. Dragging a pill
  moves its value and stores where it was dropped, as one undo step, and
  from then on it stays there. A press and release in place opens its value. A length's
  line runs through its value and a radial line points at it, so a value
  past an end of the line or outside the circle has the line run on to it
  (`Ruler::run_on`). An angle's value sits on the middle of its arc. A
  new angle against a sketch axis takes the corner on the line's side of where
  they meet, its arc as far out as the line's middle (`ruler::angle_lines`).
- A distance between two points that are not the ends of one line measures
  the way its value is placed (`DistanceAxis::placed`), live while placing
  and dragging: above or below both points horizontally, beside both
  vertically, elsewhere straight. Turning a plain value keeps the geometry
  and takes the value it measures along the new axis. A value bound to a
  parameter keeps its expression, so the geometry follows the parameter
  along the new axis.
- A dimension the sketch already defines (a diagonal of a dimensioned
  rectangle) is added as driven when its ruler converts: it shows the
  measured value in parentheses, "(7.07 mm)", in grey and never constrains.
  A dimension an expression sets (a parameter, `d/2`) reads "fx: 20 mm",
  like Fusion.
  Typing a value into it makes it driving only once it takes freedom and the
  value is reachable, otherwise a notice names the constraints that define
  it ("Still defined by Distance 20 mm"), drawn like a refused constraint's.
- An over defined sketch (a typed value, a parameter or a projection
  left constraints that contradict or repeat each other) names its
  conflicting constraints (`SketchDefinition::conflicts`,
  `System::conflicts`): those whose removal alone makes it solve without
  repeats, else a smallest set per separate conflict, keeping user and
  newer constraints over automatic and older ones. Each group of geometry
  sharing no free variable is searched on its own, trying first only the
  constraints a stalled solve leaves its gap on or whose rows repeat, from
  where it stalled, within a fixed amount of solver work (`WORK_BUDGET`
  in `conflicts.rs`), so a large sketch may name only some, or none. A Tangent touching through a Coincident, Point on
  curve or Midpoint the search leaves out takes the form it has without
  it (`sketch_solver::Swap`). The search runs once per sketch state, in
  the viewport's `SketchDefinitionNode`. Their glyphs show and their
  dimension pills draw in `DANGER`, and the sketch dialog's status
  block lists them as pills ("Vertical 2", "Distance 20 mm") in place of
  the unsolved errors: hovering one highlights its geometry, clicking
  selects it like its glyph or opens a dimension's value like its pill.
  A refused constraint names the ones it conflicts with the same way, and
  while that notice shows (4 s) each of their glyphs carries its name.
- Symmetric takes two points or two lines and a mirror line, in any order
  and from a selection like Fusion: of three lines the mirror is the one
  axis or construction line among them, else the last pick, and the two
  lines' ends mirror onto the nearer ends of each other (a shared end goes
  on the mirror line). A mirror line through a picked point (its end, or a
  point held on it) is refused, naming the point. Of several constraints
  added at once, those the sketch already implies are left out
  (`sketch_solve::taking_freedom`).
- Midpoint takes a point and a line, or three points, the one picked or
  selected last going halfway between the other two
  (`SketchConstraint::MidpointBetween`, the line's Midpoint when the two
  end one line), so two opposite corners of a rectangle and the origin
  center it on the origin.
- A constraint or dimension value (Constrain tools, Dimension, a typed or
  driving value) whose solved sketch shrinks a line to zero length, a circle
  or arc to zero radius or a closed loop of drawn lines to zero area is
  refused, naming it ("That would collapse Line 3", `Sketch::new_collapse`),
  so Horizontal then Vertical on one line or equal distances of both
  rectangle sides to an axis change nothing.
- Coincident on two circles or arcs adds Concentric. Tangent between two
  circles of different size touches from inside when one lies inside the
  other (or both centers sit on the same side of a point they share), and
  keeps that side when they move. A line tangent at a point it shares with a
  circle or arc keeps the side of the radius there that it runs to. A value
  typed into a dimension, new or existing, or a parameter it reads moves the
  geometry to the nearest shape, unless that fails to solve or turns a line
  more than 45 degrees: then lines keep their direction and length and
  circles and arcs their radius as far as the constraints allow, when that
  turns fewer lines (`solve_typed`), so a typed radius resizes a tangent
  chain and its lines follow. Selecting
  two circles or arcs shows their center distance ruler, two lines that are
  not parallel the angle of the corner they show.
- Trim and Extend act only on the editable line, arc or circle under the
  cursor (within the entity snap radius). Clicks on empty space do nothing.
  Trim removes the piece between the crossings around the click (a circle
  becomes an arc), keeps the id on the piece at the start and holds each new
  end on the curve that cut it. Construction curves cut and get trimmed too.
  A line or arc crossing nothing, or a circle crossed at most once, is
  deleted. A removed end another curve still uses stays, held on the
  trimmed curve, and a removed end hands its constraints and dimensions to
  the point it was coincident with, else they go and a notice names the
  user ones ("Trim removed Distance 12 mm", `sketch_edit::dropped`), in the
  same undo step. A trimmed line whose removed end held its direction
  keeps it as Horizontal or Vertical, when that takes freedom
  (`sketch_solve::taking_freedom`). Extend moves the nearer end of a line or arc along its line or
  circle to the first curve it meets. While Trim is armed the piece a
  click removes draws in `DANGER`, and while Extend is armed the piece a
  click adds draws like a drawing preview (`sketch_mode::edit_preview`).
- Sketch patterns (`docs/specs/sketch-patterns.md`) own their copies: the
  copies are stored geometry with derived ids, kept in line by
  `Sketch::apply_change`, and solver points computed from their sources, so
  they add no freedom. Deleting, trimming, extending or toggling construction
  on a copy does nothing, and a selection of copies of one pattern offers
  `Edit pattern` (`Edit offset`) in the suggestion bar in their place, and
  one of sources no other pattern copies offers it first
  (`Sketch::pattern_owning`).
  Opening the pattern dialog ends the drawing
  tool. While the pattern dialog is open, sketch clicks go to its
  active field. A click inside a region away from its curves while Curves
  picks, also near the origin or an axis, adds the curves bounding it, or removes them when each is picked
  already, keeping those of other regions picked whole, judged on the
  sketch without the copies of every pattern (`SketchPattern::toggle_region`).
  Copies and projected edges never become
  sources (a click on a copy, on a projected edge or in a region only
  projected edges bound says so in a notice, and a region click taking
  curves names how many projected edges it left out), and a curve drawn on a projected edge takes its place in a click
  or a region click (`Profile::tracing`). A Center click on a point of the pattern's own curves takes
  another point on its spot, a projected one or the origin
  (`SketchPattern::center_pick`). Editing a stored pattern
  keeps its type: the dialog names it without the Type segment and the
  other Pattern buttons are greyed.
- Offset in the sketch's Modify group (`docs/specs/sketch-offset.md`) is a
  sketch pattern too (`PatternKind::Offset`), one copy per source curve. A
  click on a curve while Curves picks takes its connected chain, corners
  included, up to a branch (`Sketch::connected_chain`), a click on a picked
  chain drops it, a box adds the curves it takes, and a region click takes
  its boundary. Picks that leave three picked curves meeting at one point
  are refused. A polygon's sides pick like other curves, and an offset of
  all of them follows its side count (`Sketch::offset_polygon_sides`). A
  positive distance puts a closed chain's copy outside, an open chain's
  copy to the left of its first curve's direction, decided when each curve
  is picked (the `right` list of `PatternKind::Offset`), so a closed chain
  that opens keeps its copies' side, and so does a source circle trimmed
  into an arc (`Sketch::offset_circle_to_arc`). Flip negates the distance
  or the expression it reads, and the draft holds that expression at once
  like every typed pattern number, so the copies move before Accept. The copies are solver points
  computed from the sources (`PointDef::LineOffset`, `RadialOffset`,
  `Corner`) with copied radii (`ScalarDef::Offset`), so they add no
  freedom: corners stay sharp (lines trimmed or extended, offset arcs cut
  where they meet), tangent joins stay joined, and a dimension on a copy
  drives its source. The dialog has Distance with Flip and a drag handle
  with a value box (`HandleTarget::SketchOffset`, `part/offset_box.rs`),
  which takes the digits typed while Distance takes typing, and Esc puts
  back the distance a drag or typing found. A distance that turns a copy
  around or shrinks a radius to nothing greys Accept and names the curve,
  and a stored offset that becomes too large warns in the status block,
  except in its own dialog, whose prompt names it. After Accept the offset
  draws a dimension from its top source to its copy
  (`ruler::of_offset`), whose value ("fx: 5 mm" when an expression sets
  it) reopens the dialog.
- While the build of the tab on screen runs longer than 0.3 s a notice at
  the bottom names the step it walks ("Building Shell 1",
  `build_notice.rs`), from 2 s on with its seconds, Stop
  (`msg build:stop`, `ModelCache::stop`) and a line saying what Stop does,
  below any other notice (`App::notice`). Stop ends the build (on the web
  the worker, natively its thread runs on unseen) and builds again without
  that step, which fails ("Building this step took too long, so it was
  stopped.") while it and the steps before it read the same (`Halt`,
  `WalkedStep`), also through a rename, a suppress round trip, Accept or
  an undo back to that state, and builds again once one of them changes. A
  step the web worker died in twice fails with "This step crashed the
  modeling kernel, so it was stopped." (`Halt::Crashed`). Cancel of a draft
  ends its build (`ModelCache::drop_shown`). A first build runs away too,
  an empty model standing in (natively after 1 s), while the Parts panel
  and the Export tip say "The model is building". Draft and document stay
  as they were. Drawing never builds or waits (`NoBuildsHere` asserts it in
  debug builds), and Export refuses a model not built yet ("The model is
  still building", natively after waiting 1 s, `ModelCache::built_soon`).
- Sketch polygons (`docs/specs/sketch-polygons.md`) own their sides,
  corners and construction circle the same way (`Sketch::polygons`,
  `polygon_part` ids): corner 0 and the polygon's own center are free
  points, the other corners solver points turned about the center, and the
  circle's radius is tied by an equation the sketch doesn't store, so it
  stays regular with only center, size and turn free. Each one placed
  makes its side count the next one's, remembered per user in the library
  state (`part::Shared::polygon_sides`), and a typed Sides pill only sets
  the count and leaves the second click snapping. Its dialog (Sides, Fit, Take
  control) previews live, Sides takes typing like a step dialog's first
  number, Accept keeps it as one undo step and changing Sides keeps the
  size and the constraints on the sides and corners that remain
  (`sketch_solve::polygon_moves` holds its radius), warning which ones it
  drops with the sides. A region bounded by its sides stays picked through
  a side count change (`Sketch::following_polygon`). A selection of its
  geometry offers `Edit polygon` in the suggestion bar, which opens the
  dialog like a double click, and a side within 2 px of a click wins over
  its circle (`sketch_mode::snap`). Delete on any of its geometry deletes
  the whole polygon with a notice naming Take control, Trim and Extend skip
  it with such a notice, and a pattern refuses its sides as curves. Take
  control (`Sketch::take_control_changes`) stores `SketchChange::BreakPolygon`,
  which keeps the geometry as plain geometry, and the plain Equal sides and
  corners Point on curve of a construction circle through them, as one
  undo step.
- Sketch fillets and chamfers (`docs/specs/sketch-fillets.md`,
  `Sketch::fillets`) record plain geometry and constraints they own: Fillet
  and Chamfer in the Modify group open a dialog in place of the Sketch
  dialog that picks corners (a point where two curves end, construction curves
  left out when more end there, or the two curves) and previews every change. The corner point stays as a virtual
  sharp held on both curves, drawn with dashed lines to the new ends, so
  constraints on it keep their meaning. The first corner carries the
  dimensions, other corners are Equal to it (`EqualDistance` for chamfer
  distances), and a chamfer's first distance runs along the side nearer
  the sketch's X axis (`Sketch::corner_at`), Flip swapping it. Edit
  changes the stored fillet in place (`fillet_changes`): the corners it
  keeps keep the ids of their points, curves and constraints through a
  size, type or Flip change, so what uses them (a circle on an arc's
  center, a pattern or offset of the arcs) stays. Delete on the plate, the
  arc or line, its points or the sharp deletes the whole fillet and puts
  the corners back (`SketchChange::DeleteFillet`, `corner_removal`) without
  deleting other curves: a point another curve uses stays, a new end's
  constraints go to the sharp, and a notice names the user constraints it
  removes. Take control keeps the geometry plain (`ReleaseFillet`), its
  dimensions refuse deletion, and a corner whose geometry goes is dropped
  from it with its lone sharp (`reconcile_fillets`), a dropped first corner
  handing its dimensions to the next. A dimension folding a trimmed line
  back past its corner is refused (`Collapse::Folded`). Its first number
  takes typing on open like a step dialog's (`PartWorkspace::type_fillet`).
  A selection of one fillet's geometry offers `Edit fillet` or `Edit
  chamfer` in the suggestion bar, which opens the dialog like a double click. A polygon's corner is refused with a
  notice naming Take control (`CornerError::Polygon`), a corner of pattern
  or offset copies with one naming the pattern (`CornerError::Pattern`).
- A notice at the bottom names the file an export made ("Exported
  Untitled 1.stl", "Downloading Untitled 1.stl" on the web) and replaces
  the error banner, which says why an export made none. Both show only
  on the tab that made them, while errors of the project (a failed
  autosave) show on every page. A tab's error ends with its next notice
  or its closing, a failed autosave's once a write succeeds. The web exports
  STEP, STL and 3MF like the desktop, and the dialog opens on STEP.
- An Assembly exports its shown instances where they are placed, each
  instance's solids separate and sub-assemblies flattened in STL and 3MF,
  nested in STEP. A placed sub-assembly exports as it shows, with every
  instance, since what its own tab hides stays in that tab. Exports carry
  the names the Parts panel shows (`export::assembly_product`): in STEP
  every body and instance is a product of its own named after it, the
  assembly, a Part with several bodies and the body of a one-body Part a
  product named after the document, an instance of a Part with several
  bodies one holding them, and each 3MF object takes the name of its body
  or single-body instance.
- `+ New document` opens a menu of the document kinds, Part first and
  picked by Enter. The folder and empty space menus offer `New part here`
  and `New assembly here`. Document rows show a cube for a Part and two
  cubes for an Assembly, and a document whose primary data is gone shows
  greyed and its menu offers only Delete. Part documents have no Insert,
  Joint or Ground, only an Assembly places parts. An assembly with inline
  parts gets a chevron (collapsed by default) showing them indented under
  it, their menu offers Open, Rename, Move to own document and Delete, and
  search and the recent documents list them as "Leg in Table". Pencil
  marks follow the data with the draft, so an inline part's draft marks its
  own row and tab, not its assembly's. Deleting a document or folder names
  the documents that use it (`ProjectView::users`). A click or tap on the
  project page's title renames the project, and a right press on it or on
  the project's breadcrumb segment (a long press on the title) opens the
  project's menu, as on its card. The collection page's title and its
  breadcrumb segment do the same for the collection, whose card's menu
  (right press or long press) has Open, Rename and Delete, greyed for
  Personal, the projects root itself. Deleting a collection moves its
  folder with its projects to the Trash (removes it on the web) after a
  confirm naming it and its project count, then closes their tabs and
  drops them from the recents. Delete in a project
  card's menu, also of one that can't be opened, moves its folder to the
  Trash (removes it on the web) after a confirm naming it, then closes its
  tabs and drops it from the recents and the page history. The name of a
  new collection, project or folder is kept by Enter or a press or tap
  outside its field, Esc drops it, and so does a press outside while the
  name can't name it. A new folder's name gets a numeric suffix when
  taken.
- Dragging a document or folder row (more than 4 px) shows it faded beside
  the cursor and outlines the folder it drops into: the folder row under the
  cursor, or the folder holding the row under it, open or collapsed, or the
  whole listing for the page's own folder. The folder it is already in never
  lights up. A thin line marks where a dragged document lands among that
  folder's documents, which stay sorted by name ignoring case, like
  every listing of documents and folders. Hovering a collapsed folder
  for 0.5 s opens it, Esc cancels the drag. Each tree level draws a faint
  guide line under its parent's chevron, inline parts included. Project cards
  drag onto the collection cards of the home page, and the project menu's
  `Move to collection` does the same. A taken name gets a numeric suffix,
  and a free one drops it. A finger drag on a row or card scrolls the page,
  a long press opens its menu and moving on from there drags it.
- A dragged Part or Assembly row, or inline part row, places its document
  in an Assembly through the tab strip (`place_drop.rs`,
  `docs/specs/assembly.md` section 8): an Assembly tab that takes it gets
  an `ACCENT` outline, a refusing one names why under the faded row (a
  Part tab, the loop rule, another assembly's inline part, another
  project, an open dialog, a folder), and tab tips hide during the drag.
  A drop opens the Insert draft as the picker's Insert does, closing
  Measure, Section and Box select. A drop on the tab brings it to the
  front with the draft beside the parts. Holding over it for 0.5 s brings
  it to the front and the drag goes on, and a drop on its free view puts
  the part's origin on the ground plane under the cursor, rounded to
  0.01 mm (`ground_point`). Esc cancels on either page.
- Touch in widgets (`icara::pointer`): rows, cards and the explorer act on
  a tap (a press and release within 10 px and 0.5 s), never on a finger
  press, so a finger drag on a list scrolls it. A long press does what a
  right press does (the row menu), and on the Design tree a long press on
  a row or the marker followed by a move reorders or rolls back. A mouse
  drag of a row or the marker held near the top or bottom of the visible
  rows scrolls them (`Timeline::on_edge_scroll`). The mouse
  keeps acting on press. Once every finger lifts the widgets show no hover
  (`icara::touch_hover`). Document tabs and value pills act on a tap too
  and a finger drag past the slop moves them until it lifts. A long press
  on a toolbar button with a tip shows the tip until the finger lifts,
  without running the tool. Touch density (`icara::density`) raises rows,
  buttons, menu rows and pick chips to 44 px, draws toolbar buttons at
  48 x 52 px with 11 px labels and the tool strip's at 54 x 54 px, and
  eye toggles, glyph buttons, tabs and
  text fields take fingers within 44 px (`icara::hit_area`) while they
  draw smaller. The `View` menu then opens
  below its taller button and scrolls when the window is short. Touch
  density turns on once the first finger of the session lifts, so that tap
  lands where it pressed, on Compact and Phone windows
  (`layout::SizeClass`) and with the `Touch-sized controls` setting of the
  `View` menu, saved in the library state.
  Prompts and hints say click after a mouse and tap after a finger, by
  the last pointer event (`icara::pointer::tap_word`), and change word as
  soon as the other device moves.
- Size classes (`layout::SizeClass`, `layout::Page`, `docs/specs/ux-core.md`
  section 5): Wide from 1280 px, Medium from 900, Compact from 600, Phone
  below, and a window under 560 px tall counts one class smaller. Wide and
  Medium keep the tab strip, the toolbar and the left column, which the
  panel button in the title box hides. It then floats at the same spot and
  a dialog moves beside it. When the panels don't fit the left column or
  the drawer, a Part's Parameters folds to its title row with its count
  (none while it has no parameters) first (`ShareColumn::fold_last`), until a press on that row, adding a
  parameter or editing one opens it for the session. When they still don't fit, the first (Design, an
  Assembly's Parts) keeps at least the
  lower of its content and 40 % of the column, and the others give up
  height in proportion to their content down to 120 px each
  (`icara::share_column`). When that doesn't fit either, the first gives
  up its 40 % down to 120 px, no panel goes below the lower of its
  content and 120 px, and a column still too short scrolls like the
  drawer. A panel that gives up height scrolls inside
  itself. Compact shows the toolbar alone and Phone no
  header. There the panels open as a drawer over the dimmed view from the
  round panel button at the bottom left, next to the document switcher (a
  list of Projects and the open tabs, a name two tabs share with the
  project and folder under it in grey on one line like a tab's tip, the
  collection first where two projects share the name too, cut in the
  middle where it doesn't fit, a
  sideways swipe switches to the neighbour tab), and Phone floats Undo and
  Redo at the bottom right, in
  sketch mode after `Finish` (`History::finish`, filled in ink, the
  switcher's name cut short with an ellipsis to make room), and draws the view cube two thirds as large. A tap on the dimmed view, a
  swipe toward the edge, Esc (with the title menu and a title rename in
  it, but an open row menu first on its own) and a dialog opening close
  the drawer. A window moving between
  Wide or Medium and Compact or Phone shows the panels by its default.
  The shell places the workspace's dialog (`Panels::dialog`): floating on
  Wide and Medium, else a bottom sheet in portrait and a side sheet on the
  left in landscape, with the floating buttons and the suggestion bar on
  its edge, and a dialog moving between these
  places frames the scene again. A window moving between these places
  while no dialog shows pans the scene out from under the panels and the
  suggestion bar like a dialog closing. On Phone a sketch has no sheet: a chip at
  the top left names it (`Sketch 1 on XY`, `workspace::Layout::chip`),
  carries a warning mark while its status block holds an error or a
  warning or its Offset holds no value, shows the pick prompt under it and opens a popover with Plane,
  Offset, the three checkboxes, the status block and `Cancel sketch`
  (`icara::Dialog::chipped`). A press outside the popover, Esc or the
  Plane field picking closes it, and framing counts only the chip. In
  sketch mode Phone shows a tool strip on the suggestion bar
  (`Panels::strip`, `icara::tool_strip`): one row scrolling sideways with
  Select, Line, Rect, Circle, Arc and Dimension first, then Slot, Trim,
  Extend, Offset, Construction, Project, Fillet, Chamfer, Mirror, Linear
  and Circular, each pressed, armed, locked by a double tap and with its
  `▾` like its toolbar button, and framing counts it with the bar
  (`Layout::with_strip`). A bottom sheet
  opens short, down to its first number field (else its first pick field
  or checkbox, `icara::first_input`, the Joint sheet down to Snap 2, an
  Extrude or Hole To face down to End face, `icara::short_end`), framing counting the floating buttons on its edge
  as covered, and grows to every input (both at
  most 60 % of the window) from `All inputs`, a tap on its title or a drag of its grab bar, which snaps
  to the nearer height. A drag down past half the short height collapses
  it to its title row, status block and footer, and a tap on the title, `Inputs` or the
  grab bar opens it short again, as does typing into a dialog number. A side sheet collapses from `Hide` in its
  title row to a box at the top left and opens from `Inputs`. Collapsing,
  opening, growing or shrinking a sheet frames the scene like a dialog
  moving place. Medium and Compact show every tool and grey
  the ones that can't run with their reason, like Wide, so a tool's place
  never depends on the document's state, groups
  that don't fit scroll sideways inside their border by wheel, touchpad or
  finger (`icara::side_scroll`) and give up width in proportion down to
  three tools (`icara::share_row`), past that the groups after the
  history group scroll sideways as a whole (`side_scroll_fill`), a group's
  own tools first, while Undo and Redo stay at the left, and `All tools` at
  the right, never covered, opens the tool gallery. A tool armed while
  less than half of it shows scrolls into view (`side_scroll::armed`), in
  the Phone tool strip too. The suggestion bar's `More` (which heads it with a group
  `For this selection` holding every candidate of the bar) opens it too,
  on Phone the only way to it: every group with every tool as tiles of one
  size, `Invalid` ones greyed with the start of their reason and all of it
  on a press (`icara::press_tip`), the armed tool's tile armed and a
  pressed one pressed (Select while no tool is armed) like their toolbar
  buttons, a tap on the armed one disarming it, `Complete` ones dotted. On Compact and Phone the
  suggestion bar sits beside or above the floating buttons. The Projects
  page drops the tab strip on Compact and Phone, lays its cards in 3, 2 or
  1 columns, puts the Collection or Project panel with its filter in the
  drawer, and on Phone heads the content with its parent page, imports
  from `Import` beside Recent projects and searches from a round button at
  the bottom right.
- On the web the canvas covers the visual viewport, so the layout follows
  the window and the on-screen keyboard (`web.rs`). The page covers the
  whole screen (`viewport-fit=cover`) and the view runs under the notch
  and the home indicator, while panels, buttons, the view cube and
  framing keep inside the safe area (`web::safe_area`, read from
  `env(safe-area-inset-*)`, without its bottom while the on-screen
  keyboard shows), and so does the Projects page. A text field wrapped in
  `icara::system_keyboard` and focused after a finger focuses a hidden
  `<input>` the browser opens its keyboard for, and takes its edits and
  caret moves. A finger focuses a field on lift, so a drag starting on a
  field scrolls. Browsers open the keyboard only for a focus inside the
  `touchend` handler, so the page focuses the input there when the finger
  lifts on the field the app last placed it over, or when the tap asked
  the app to focus a field (`icara::system_keyboard::focus`, used for
  every programmatic focus of such a field, such as Rename or a dimension
  value). Text typed while no field has the keyboard is dropped. When the
  page hides or goes away (`visibilitychange`, `pagehide`, `web::hides`)
  the app writes what autosave holds and the shown camera at once
  (`App::save_now`, `docs/specs/saved-format.md` section 10). A browser
  without WebAssembly exception handling (exnref), or with neither WebGL 2
  nor a WebGPU adapter, gets a plain page from `index.html` naming the
  versions that work (Chrome and Edge 137, Firefox 131, Safari 18.4, from
  MDN's compat data) and the app never starts. Until the app draws, the
  page shows a loading line, which says the app could not start when a
  download or the start fails, and that it takes long after 2 minutes,
  both with reload or another browser to try.
- `New part` in an Assembly makes an inline part "Part N" (a part data of
  the assembly's document, listed in its `parts`) with one instance whose
  origin sits where Insert places a part, 10 mm past the parts already
  placed on +X (the origin in an empty assembly), as one undo step, and
  opens it in its own tab "Part 1 (in
  Table)". Its title box shows the part's name with "in Table" below, its
  menu adds Move to own document and Show assembly, and Rename renames the
  inline part. Move to own document makes a Part document named after it
  in the assembly's folder (`Leg`, then `Leg (2)`), the instances keep
  placing it, its open tab follows it (tabs are keyed by data, the shell
  updates `Tab::document` after every message), and Undo in the tab where
  it was chosen moves it back. Deleting an inline part takes its instances
  and the joints on them, behind a confirm naming them. A part with nothing
  modeled yet shows no error dot.
- An Assembly tab lists its instances in `Parts` (pin when grounded, `free`
  for a part no joint or grounding holds, error badge with the reasons
  as its tip, its own and "Revolute 1 failed: ..." per failed joint on
  it, eye, menu Rename, Move, Ground or Unground, Open, Move to own
  document for inline parts,
  Delete, double-click opens the source, inline parts noted "in this
  assembly", a name and note too long for the row ending in an ellipsis
  with a tip showing them whole, inline parts no instance places greyed
  with `Place`, and with one part placed and no dialog open a note under
  `+ Insert` that a second part joins them) and its joints in `Joints` (hover shows
  both snaps and outlines both parts, double-click edits, a press selects
  the row until a press outside the rows, a view selection or Esc, and
  Delete then deletes the joint as one undo step, and a snap repaired or
  found by its position draws a warning mark, "Snap 1 was found by its
  position, check it." as its tip and in the Joint dialog with Pick again,
  until that snap is picked again). An instance not renamed shows its source's
  name, numbered from its second placement ("Leg 2", "Untitled 1 (2)"),
  and keeps its number when others go, like Fusion. Insert (I) opens
  the picker of the assembly's own parts ("In this assembly") and the
  project's Parts and Assemblies, greying the assembly
  itself and every document that already uses it (the loop rule), then an
  Insert draft beside the parts already placed, with the manipulator and
  the placement fields, framed like a dialog opening and zoomed out when
  the new part lies out of the view. The first instance is grounded. Move (M), a tool in
  the Assemble group after Joint, is an edit draft of the selected
  instance's placement, offered only while it is free
  (`BuiltAssembly::freedom`), its tool and menu entry greyed and naming
  what holds it otherwise (the joint, the grounding, or a part with no
  design yet), which M on such a part shows as a notice. Ground (G) is a
  direct change that keeps the part where its joints show it, storing
  that placement in the same undo step, so the joints still hold.
- A left drag (one finger) on an assembly part moves it like Fusion
  (`viewport/part_drag.rs`, `assembly/drag.rs`, `docs/specs/assembly.md`
  section 7) while no dialog, field, menu, Measure or Section is open: a
  part placed by one Revolute, Slider or Cylindrical joint turns or slides
  along it (`BuiltAssembly::freedom`, parts jointed onto it follow) and the
  drag stores the joint's Angle and Offset, snapped like a draft handle
  unless Shift is held. It stops at the joint's limits, also from a joint
  handle or the Joint dialog's Offset arrow, the axis drawing the limits
  and the label naming the one it reached ("Angle 110° (maximum)"). A
  free part or any part of a group without a
  grounded part moves the group root's placement in the view plane. Held
  parts (grounded, placed by two joints, in a group with a loop) pan. The
  session previews the drag (`AssemblySession::drag`), release commits one
  undo step and a drag back to its start stores nothing. Esc, a second
  finger, Undo, a dialog or menu opening or Ground cancel it.
- A selected assembly part shows its handles while no dialog, field, menu,
  Measure or Section is open (`docs/specs/assembly.md` section 2). A free
  part shows the Move draft's manipulator at the middle of the part's box,
  and its rings and typed Rotate values turn the part about that point,
  also in the Move and Insert drafts. The first travel of a handle opens
  the Move draft with the drag's placement as its opening state, the
  dialog staying open after the release. Manipulator drags snap their
  travel (1 mm, 15 degrees), so a drag released back at the stored
  placement drops the draft and keeps the selection, like the Part's
  selection handles. Esc during the drag closes the draft it opened and
  selects the part again, else puts the part back where the drag found
  it. A part placed
  by one joint shows only what the joint leaves free
  (`viewport/joint_handle.rs`): an `ACCENT` turn arc with a knob about the
  joint axis for a Revolute, an arrow along it for a Slider, both for a
  Cylindrical. A drag on one stores only its Angle or Offset, like a drag
  on the part, as one undo step, and nothing under a hovered or dragged
  handle hovers. A grounded part and a part held by its
  joints show no handles but a lock mark whose tip names what holds it
  (`AssemblyWorkspace::move_blocker`), and a part whose group a drag
  moves shows none. Under touch density these handles, the lock mark and
  the Assembly's manipulator (`Manipulator::touch_sized`) draw one and a
  half times as large and take fingers within 22 px of their lines.
- The Joint dialog (J) picks Snap 1, then Snap 2, with the parts held still
  while picking. The face under the cursor (off the model, the face the
  view shows just across an edge within 12 px, else, untinted, the face
  along it that faces the camera most) is tinted and offers its snaps
  (`model_picks::snap_at`): a flat face, within 16 px, its edges'
  midpoints, corners (also the ends of arcs and splines, X along the edge
  there) and circle centers, else the center of its circular edge (a
  hole's, a rounded corner's arc) within the edge pick radius (12 px, 20 px
  under touch density, so a large hole's center takes no aim at it), the
  end of the hole whose closed rim it is in place of either center (of
  one within 16 px only while no other circle of the face shares it, and
  never a pin's end from its own end face), else
  its own center (a face center off the face's material, in a hole, gives
  way to the circle centers, so a hole wins over the ring around it, like
  Fusion), a cylinder or cone the
  center of the rim whose edge lies nearest the cursor, while within 16 px
  of it or in the third of the face next to it, on a cylinder its end at a
  closed rim (`CylinderEnd`, stored by the rim, Z along the normal of the
  flat face across the rim, else along the axis away from the cylinder, so
  a chamfered pin ends where its chamfer starts), else its axis middle, like
  Fusion, and another curved face (a sphere, a torus, a fillet) the nearest
  of its edges' snaps. While Snap 2 picks, the part of Snap 1 neither
  hovers nor takes the click when another part shows, and a click putting
  both snaps on one instance is refused with a notice (two instances of
  one document are fine). A joint whose two snaps are open cylinder
  ends, a boss on one and a hole at least as wide on the other
  (`joint::FIT_TOLERANCE`), seats the boss inside the hole, the Z of
  both snaps along each other (`Joint::seats_inside`, `Joint::facing`,
  judged at every build into `BuiltAssembly::seated`), so a pin end on a
  hole's end slides in from that end, and the dialog beside Flip and the
  Joints row tip say "Seated in the hole" or "Not seated in a hole".
  Other snaps face each other. The hovered
  candidate shows a triad (X red, Y green, Z
  blue) with its name beside it ("Circle center", "Face center", "Edge
  midpoint", "Corner", "Cylinder end"), picked snaps smaller ones, and the joint axis is
  an `ACCENT` line through Snap 2 moved by the joint's offset (in the dialog and on a Joints
  row hover) with a turn arc and slide arrows for the motion left. While
  no field picks, an arrow on that axis (`AssemblyWorkspace::offset_handle`)
  points the way a positive Offset moves the moving part, also for a
  Revolute or Rigid, and a drag on it sets Offset as one draft step. It
  starts past the triads and the turn arc with a plus past its tip, and the
  axis line then ends where it starts, without slide arrowheads. A value
  box beside its tip (`assembly/offset_box.rs`) reads the Offset with its
  sign, live while the arrow drags, and takes typing like a step's value
  box: a click opens it, a digit typed while Offset takes typing types
  into it, Enter or a press outside keeps the value, Esc puts it back. It
  keeps clear of the panels framing counts and the floating buttons
  (`view_frame::box_covers`), on the arrow's other side or the nearest clear spot,
  and takes the arrow's side clear of the moved part when one is. The
  chip of the part the build moves says "moves", and that part is outlined
  in `ACCENT`. Switching the axis carries the offset over to the new axis.
  Under Angle, `Limits` has a checkbox per limit of the motion (Minimum
  and Maximum angle for turning, offset for sliding, `JointLimits`), which
  starts at the current value once checked (unchecked, a greyed field
  holds its place). `Joint::apply_change` clamps
  the angle and offset into them, so a typed value past a limit holds at
  it ("Held at the maximum, 110°.", the field showing the held value once
  the typing is kept), and a Minimum above the Maximum is
  refused. A limit typed digit by digit clamps against the angle and
  offset from before its typing. Tab and typing reach the shown limits
  after Angle. A joint closing a loop shows no `Limits`, and typing and
  Tab skip them. Limits read in the joint's own direction, positive along
  the turn and Offset arrows, so a hinge opening against them reads -110
  to 0. The axis draws the limits where the part the joint holds still
  sets them (`Joint::motion_frame`): an arc with ticks and a line at the
  current angle, bars across the axis for the offset.
  An edge or vertex snap names the face it sits on, and `Use the other
  face` puts it on the other face along its edge (an edge picked from the
  front face of the usual view takes the front face). A new second snap
  sets the axis to Y for edge and vertex snaps, Z otherwise, unless the
  axis was chosen. A new joint is named after its type ("Revolute 1"),
  and a joint the user never renamed takes the new type's name when its
  type changes, also while editing it. A joint closing a loop greys the
  Angle of a turning kind and the Offset of a sliding one, which the other
  joints set, with a tip saying so (`AssemblyWorkspace::idle_reason`), and
  typing and Tab skip them.
  The Insert, Move and Joint dialogs' first number takes typing as they
  open, like a step dialog's.
  Tab in a number of the Insert, Move or Joint dialog keeps the value and
  moves typing to the next number (outlined in `ACCENT`), so letters are
  shortcuts again and a digit types into that number. Enter keeps a typed
  value with the dialog open, Enter with nothing typed accepts it.
- Section, Measure and the view controls are shared by both workspaces
  (`crates/cadara/src/analysis.rs`). Measure picks faces, edges and,
  within 16 px, their ends and centers as points. A click on an edge's
  middle measures the edge (length, radius of an arc), one on a flat face
  the face, parts selected in an Assembly count as picks, and a
  pick after two starts a new measurement, like Fusion. Sections are
  saved per user in `PersistentUserData`, outside undo like the camera.
  Each one is a row
  with an eye in the Sections panel, between Design and Parts in a Part and
  after Joints in an Assembly, shown once one exists. Shown sections cut
  together, the view keeps what every plane keeps. At most six cut at once,
  the open draft first, and the rows of the others say so. Section (`V`)
  opens the panel on a new section, a double-click or the row menu (Edit,
  Show or Hide, Delete) on a saved one. The panel edits a draft: Accept saves
  it and shows it, Cancel drops the changes, Esc stops picking a plane or
  closes an unchanged panel. Its Plane field has the origin planes as XY,
  XZ and YZ buttons under it like Datum's, so a plane inside the body picks
  too. Picking a plane sets the offset through the
  middle of the box around the model built to its end, along the plane's
  normal (into the body for a face), and hides the side toward the camera,
  so the cut shows its cap like Fusion's. The row being edited greys its eye. A row
  shows lost only when its face or datum is missing from the model built
  to its end, not while it is hidden or edited. Caps draw warm paper with
  hatching at a different angle per plane, and a dark outline where the
  planes cut the faces and where two caps meet. Caps never pick. A sketch's
  slice shows a plain light slab instead. Caps and the slab sit just behind
  their plane in depth: edges on or in front of the plane draw over them,
  and what lies deeper in the cut solid hides behind them. An assembly
  saves its camera per user like a part, and an open assembly draft is kept
  in `draft.recovery` and guarded by `draft.opening` like a step draft.
- Opening a tool fills its pick fields from the selection
  (`selection::Preselection`): each field in dialog order takes the picks it
  can hold that no earlier field took, picks no field holds are ignored.
  Faces stand for their edges in Fillet and Chamfer (only the sharp ones
  when a face has any), also when clicked
  while the Edges field picks (a click on a face whose edges are all picked
  drops them), and a Fillet or Chamfer keeps the size its open dialog shows
  when edges are picked into it, like Fusion. A selected Parts row stands
  for its body in Pattern (which then copies Bodies) and Move, a selected
  Design tree row for its feature in Pattern's Features (a press on the
  toolbar keeps the row selected, a press elsewhere or Esc ends it), Extrude
  takes selected regions over faces, and a sketch Mirror takes a selected
  construction line as its mirror line. The selection, the Parts row included,
  ends once the tool opens. The dialog then picks into its first empty required
  field, else into its first field when picking there keeps the preview
  (regions, sketch curves and edges). Editing a step opens it the same way, the
  field showing what it holds. Finish and extrude picks the sketch's filled
  regions (`Profile::filled_regions`), and an Extrude, Revolve or Sweep
  opened without regions on a sketch nothing builds from yet picks its
  filled region when it has exactly one. A region inside an odd number of hole
  loops stays out and one inside an even number (an island in a hole) is
  picked, so holes stay holes until clicked. When the drawn curves alone
  close a region, pattern copies counted as drawn, Finish and extrude picks
  only the regions lying in a filled region of the drawn curves alone
  (`Profile::drawn_filled_regions`), so ribs drawn on a projected edge or a
  circle drawn in a projected face extrude alone and a rectangle drawn
  around a projected face extrudes whole. An Offset copy draws a wall beside
  its source (`Profile::offset_filled_regions`, also for a tool opened by
  hand), judged per region by a point inside it: a region inside an outward
  copy's closed loop of an outline and outside that outline is filled when
  it lies inside an even number of the other closed loops of the curves
  without offset copies, any other region when those curves fill it, and
  never one inside an inward copy's closed loop of an outline. An outline
  is a closed loop of sources those curves fill just inside. So outward
  offsets of an outline add every ring to the plate, an inward one leaves
  only its wall, holes stay holes wherever they lie, an offset of a hole
  changes nothing, and copies that close no loop add and remove nothing. A sketch whose drawn curves close
  nothing picks every filled region. A tool opened by hand reads the stored
  sketch, where projections have no curves, so it never picks theirs.
- Model tools judge their fit the same way (`tool_fit::ToolFit`):
  `Complete` when the selection fills every field the tool needs, `Partial`
  when the tool opens with some or none filled, `Invalid` only when the
  document lacks what the tool needs (no body for Fillet, no sketch or body
  for Extrude). Invalid tools are greyed with the reason as their tip, and
  a tool with a key names the key after its tip, or else after its name
  ("Line (L)"). A
  selection never greys a tool: picks no field takes are dropped, and the
  tip says which.
  A press on a greyed tool shows that reason under it for 3 s
  (`icara::press_tip`).
- Handles on the selection (`viewport/selection_handle.rs`) show while no
  dialog, sketch, Measure or Section is open and the selection fills Extrude
  or Fillet completely: an arrow on the last picked flat face or region,
  a knob with a short arrow at the middle of the last picked edge. The
  edge arrow points into the material at a convex edge and into the empty
  corner at a concave one. Dragging opens the draft on the first value
  away from zero and sets its first number: the face arrow adds outward
  and subtracts inward, the knob fillets along its arrow and chamfers
  against it until the dialog's Fillet or Chamfer switch fixes the kind.
  The dialog stays open after the release until Accept or Cancel, and the
  drag's values are the draft's opening state, so Undo never shows the
  defaults. A drag released at zero drops the draft and keeps the
  selection, a press and release in place is a plain click. A draft's own
  knob released at zero keeps the size it had last.
- Every drag handle of a draft has a value box beside its tip
  (`part/value_box.rs`) with the number's label, value and unit, kept
  clear of the panels and floating buttons like the Joint's Offset box. A
  click types into it, Enter or a click outside keeps the value, Esc puts
  the old one back. A kept value that changed the number moves the view
  only when what the draft adds or removes (`DrawnPoints::changed`)
  reaches under a panel or out of the view: it pans the scene into the
  free area at the zoom it has when the scene fits there, else frames like
  an opening dialog, and after a zoom the user chose zooms out too when a
  pan cannot fit the change, unless a press in the view kept it. Lengths snap to the round
  step (0.01 to 100 mm in 1, 2, 5 steps) at most a fifth of the distance
  dragged and a tenth of the value, never finer than a step that spans
  4 px on screen (8 px for a finger), so a drag gets coarser the farther
  it goes and finer toward zero. A finger drags a length along the
  handle's direction on screen, at least at the view's scale and slow
  enough that a step of a tenth of the value, at least 1 mm, spans 8 px
  (`value_handle::Travel`), so a handle seen nearly end on or a small value
  stays in reach while the handle lags the finger.
  Angles snap to 15, 5 or 1 degree as the knob's circle has a radius
  under 150, under 600 or more px. Shift drags freely.
- A step dialog's first number takes typing as soon as it opens, also
  while a pick field picks (`PartWorkspace::typing_target`), not while an
  Image calibrates: its value box, or its dialog field while no box shows
  for it, is outlined in `ACCENT`. A digit, `.` or `-` that no text field
  takes (`keys::shortcut`) replaces the number and keeps typing there,
  keys that follow append, letters stay shortcuts. Enter keeps the typed
  value, Enter with nothing typed finishes the dialog (the sketch stays
  open), Tab moves typing to the step's next number (after the last to the
  first). Enter, Tab and leaving the field frame like the value box. Esc
  reverts the draft to where typing started, leaving no undo step, or,
  when the draft changed otherwise since (a pick), puts back only the
  number as its own undo step. A menu,
  the pick list or the Delete parameter confirm keeps digits and Enter
  from the draft. In sketch mode a digit nothing takes shows what to do
  ("Pick what to dimension first", `PartWorkspace::drop_sketch_typing`).
  Sketch notices like this float above the suggestion bar
  (`Panels::notice`), so the dialog never moves, and a notice past six
  words shows longer the more words it has (`history::notice_time`). The sketch pattern
  dialog's numbers take typing the same way while no field has the focus
  (`PartWorkspace::pattern_typing_target`): a digit replaces the number
  and focuses its field, Esc puts it back, Tab moves typing to the next
  number and Enter keeps the typed value, or with nothing typed accepts
  the pattern.
- A click on a Parameters row's value opens the row with the value
  selected, a double click on the row with the name selected, and Tab
  from the name selects the value, so typing replaces it. A new row's
  fields read Name and Value. A plain number shows the unit the inputs
  reading it take, directly or through other parameters (mm when nothing
  reads it, none when they disagree or take a count). The names sit in a
  column as wide as the widest of them, at most 90 px, past which a name
  ends in an ellipsis and its tip shows it whole.
- The suggestion bar (`part/suggestions.rs`, `assembly/suggestions.rs`,
  `Panels::bar`) floats 16 px above the bottom, centred in the width right
  of the left column and, while one is open, a floating dialog, whatever
  their heights (`view_frame::suggestion_bar_place`): the selection's name
  and the first entries of a fixed list per kind of selection that the
  selection fills (`docs/specs/ux-core.md` 3.2). A tool needs its fit
  `Complete`. A tool with a preset, such as a circular pattern about a
  circular edge, is judged with it and also shows as `Partial` when it
  drops nothing. Nothing selected offers Sketch. An empty part's origin
  planes show and pick without a tool (`origin_planes`): a picked one is
  the selection, offers Sketch on it and Datum, seeds the Plane of Sketch,
  Datum and Image, and drops on Esc or a click on nothing
  (`plane_missed`). A line already held horizontal or vertical gets
  neither Horizontal nor Vertical, and Dimension shows while more picks
  can still complete it, so one point offers it. Two points and a line get
  no Distance, and a line and a circle or arc no Coincident, as in Fusion.
  Three points offer Midpoint, its tile naming the point selected last,
  which goes between the other two ("Midpoint at origin").
  Dimension measures a line and a circle or arc from the line to the
  center. A selected Joints row offers Edit and Delete, like its menu.
  Two selected parts offer Joint and Measure. Joint (also from the
  toolbar or J) then opens with both snaps on the parts' origins, Flip on
  so the parts keep their turn, a grounded part as Snap 2
  (`AssemblyWorkspace::selected_origins`), and Measure takes selected
  parts as picks, measuring their minimum distance. Its size is fixed per
  size class (`icara::suggestion_bar::Shape`,
  `Layout::bar_size`, beside a side sheet too): five tile slots and `More`
  on Wide and Medium, three on Compact and Phone, where the label is a line
  above the tiles, and empty slots draw dashed. It shows in every document
  while no step dialog, sketch pattern dialog, Section, Insert, Move, Joint
  or Measure is open, greys and takes no presses during a drag, framing
  counts it as covered in every mode, and an armed tool (a sketch tool, or
  Sketch while it picks a plane) takes over its label with the tool's name
  and prompt (`sketch_mode::next_click`, `constrain::prompt`) and its first
  tile with `Done`, which does what Esc does, a Constrain tool's picks
  showing as numbered chips (`constrain::next_picks`), and a two-finger
  undo notice shows above it.
- Esc backs out one level per press: it closes an open pick list, then
  cancels a box being dragged, then puts back the number being typed into
  (its value box or dialog field), then cancels a handle drag (a drafted
  value returns to where the drag found it, a draft the drag opened
  closes), then cancels a point or curve drag, then ends a running Line
  chain, then ends the active tool, then Box select chosen for the next
  drag, then clears the selection, then stops the active pick field, then
  closes the open dialog. A draft with changes (a sketch, a step dialog,
  the sketch pattern
  dialog, a section or an Assembly draft) never closes on Esc, only Cancel
  discards it, and that Esc shows "Press Cancel to discard the changes" at
  the bottom. The
  Dimension tool armed without a selection stays armed after each dimension, like Fusion's: an Esc
  while one waits for its placement or value cancels that one, the next
  ends the tool. Opening Measure or Section ends the Design tree and
  Parameters selection, so Esc reaches them: an Esc drops Measure's picks,
  the next closes it.
- Every dialog, the sketch and sketch pattern dialogs included, shows the
  step's errors, warnings and draft notice in one status block, above its
  inputs except in a step dialog and the Insert, Move and Joint dialogs.
  These show it above the footer (`icara::Dialog::hint`), in a sheet too,
  with the hint of a number whose text they don't take ("Depth: Enter a
  length other than 0, like 10 or 5 mm.", the field outlined in `DANGER`)
  and a Joint number a limit holds ("Angle: Held at the maximum, 110°."),
  followed by what the step still needs before Accept ("Pick the face to
  extrude up to.") or, while a Joint snap field picks, its prompt, so a
  line that appears after a press or a key in the dialog moves none of its
  rows. The sketch dialog (in a Phone chip's popover too), the sketch
  pattern, sketch Fillet and Chamfer and Polygon dialogs show the hints of
  their numbers above the footer too, the sketch dialog also its pick and
  tool prompts (a bottom sheet grows by that line), and its freedom line
  holds its place once it has a plane. A number reading
  an expression shows its value ("= 12 mm") left
  of its box where its label and the value fit beside it, else under the
  box on a line the field keeps while empty. An Extrude or Hole with All
  keeps a greyed Depth row reading "Through all" (a Hole its Tip rows
  too), a Hole with To face its End face field in the Depth row and its Tip
  rows greyed, so pressing an Extent button moves neither it nor the rows
  below. Leaving To face picks into the field the dialog opens with.
  An error that names a pick input offers Pick again, which
  activates that field, and so does the warning of a Fillet or Chamfer
  counting the picked smooth edges (`Shape::is_smooth_edge`), which stay
  as they are while the sharp ones build. Looks right accepts a pick
  repaired from its neighbors or its position, and that warning stays while a pick field
  turns the preview off. Hovering an error that names a picked edge
  ("Edge 2") draws that edge hovered, also over the field's picks
  (`ModelingViewportState::named`), until the pointer leaves the line,
  the line goes, the dialog closes, an undo or redo or the tab is left.
  The draft still builds aside then, so a step that fails says so too.
  A step never builds from a pick that may have changed, or from a failed
  input, without saying so: a wrong shape with no warning is the worst
  outcome, a warning with Pick again or an error is fine. A picked region
  found again by its point or its curves (`Profile::covered_by`) warns with
  Pick again and Looks right, which keeps the pick and its names and stores
  the regions it covers now, so the warning returns only when they change.
  Each Looks right keeps the picks of its own warning. The sketch dialog
  folds its lost projections into one error whose Delete removes them and
  their constraints as one draft step, and those of a suppressed step into
  one line naming it, without Delete. A step reading a
  sketch with errors (its profile, path, sections or a line it turns about
  or moves along, `ModelingOperation::read_sketches`) warns, naming
  the sketch ("Sketch 3 has errors, so Extrude 4 may be wrong."), and one
  whose sketch failed names it in its error ("Sketch 3 failed, so Extrude 4
  can't build."). A Fillet or Chamfer that lost some of its edges rounds
  the rest and warns how many it lost, with Pick again, and fails only
  with none left.
  A sketch whose closed profile (curves joined end to end without a
  branch) crosses or touches itself warns "The profile crosses itself,
  check its dimensions." (`profile::chain_crosses_itself`).
- A fillet or chamfer on at most four chains of edges that does not build
  names why (`walk/edge_feature.rs`): a corner it can't end at, when
  picking the sharp edges meeting there builds, else a size that built in
  up to three tries below the one asked for, rounded down to two digits.
  It blames the face beside an edge only when the room that face leaves
  lies within 1.5 times of that size and, with several chains, that edge
  alone fails too, and names a face under 0.1 mm wide by its width. When
  that edge builds alone and the room is half the way to another picked
  edge across the face, it names both edges as meeting there. Else
  the text says what to try. A chain of tangent edges the kernel refuses
  from the picked edge builds once more from another of its edges. A
  handle drag skips that retry and the diagnosis until its release, and
  the diagnosis starts no trial build 1 s after the failure
  (`DIAGNOSIS_TIME`). A
  revolve whose profile crosses its axis is refused, and a shell hollows
  only the solid holding the opened faces and fails when the result has
  no volume, inward is not smaller, or the kernel's checks find it
  invalid, which run last since they can crash on a solid without volume.
- A Line chain ends, with Line still armed, on a click that closes a loop:
  on its first point or on a free end of curves joined to the line
  (`sketch_mode::closes_loop`), like Fusion. Once it drew a line its last
  point draws a check dot (`ToolState::chain_end`, a widget that lets
  clicks through), and a click or tap that would snap onto that point (or
  lands on the dot with snapping off), so also a double click, or Enter
  ends the chain the same way, while a nearer point or a click closing the
  loop draws (`on_check_dot`). Its hover shows no line.
  Done (`SketchMessage::Done`) and Esc end a
  chain that has a point placed first, and the tool on the next press.
- Undo inside a draft steps the draft's own history, Accept (Finish for
  a sketch) makes the whole draft one undo step. Outside a draft the tips of
  Undo and Redo name the step or change they reach ("Undo Extrude 1
  (Cmd+Z)", a rename of a step, part, parameter, joint or the document "Undo
  renaming to Bracket", a deleted step "Undo deleting Extrude 1", a step
  moved in the Design tree "Undo moving Fillet 1", a suppressed step "Undo
  suppressing Extrude 1", in an Assembly "Undo inserting Leg 2", "Undo
  moving Leg 2", "Undo grounding Leg 2", "Undo turning Revolute 1" and
  "Redo deleting Leg 2", while an undone delete reads "a part" or "a
  joint" since the part or joint is gone, `Project::history_changes_in`).
  An undo in the middle of a line chain
  moves the chain's end back to the last of its points left, else restarts
  the chain (`ToolState::forget_missing`). A sketch with nothing of its own
  to undo greys out Undo and Ctrl+Z only shows a notice.
- An extrude's depth is signed along the profile normal: outward for faces,
  the sketch plane's normal for sketches. Until the user picks Add, Subtract
  or New body, a negative depth subtracts and a positive one adds
  (`Extrude::mode`). A picked mode stays. A negative depth adds while the
  part has no body yet, and a depth that leaves Distance or Symmetric or
  reads a parameter keeps the mode it has then. Flip in the Extrude dialog
  (Distance only, pressed while the depth is negative) negates the depth,
  or the expression it reads, and the mode follows the new sign like Fusion
  until one is picked, so a Flip into the body cuts. Picking Add or
  Subtract keeps the depth's direction. A cut that removes nothing and an
  add that adds nothing (all inside the body) warn in their dialog, naming Flip for a
  Distance extrude with a picked mode. While the depth's sign sets the
  mode, an add names Subtract and a Distance cut Flip and Subtract. A cut
  that would remove the whole body fails, saying so, and keeps the body. An added Extrude, Revolve, Sweep or Loft fuses only
  with the bodies it touches, and one that touches no body warns that it
  makes a separate part, in its dialog and on its Design row, as does a
  first one whose pieces don't touch (a picked island in a hole, "This
  makes 2 separate parts, since its pieces don't touch. Pick New body if
  that is intended."), with Pick again on its profiles, until New body is
  picked, which builds the same parts.
- A previewed draft draws what it adds green and what it removes red, both
  translucent. Extrude, Revolve, Sweep, Loft, Pattern and Hole record their
  tool, every other step (Fillet, Chamfer, Shell, Move) records the
  difference of the body before and after it, and when those volumes don't
  add up its faces are tinted instead. The removed volume and its edges also
  draw faded where the model hides them, so a pocket's depth shows from
  outside. While a handle drags, the faces are
  tinted and the difference shows on release. The walk also records where the drag
  handle on the step's first number sits (`ToolPreview::handle`). The
  Parts panel lists the parts the previewed step makes, also while editing
  a step, unless it adds more than once like a pattern's copies.
- Pattern copies features or whole bodies (the dialog's Objects switch).
  Bodies are picked by any of their faces or their row in the Parts panel,
  and a picked body highlights whole. A body row selected before pressing
  Pattern opens it on that body. Copied bodies fuse into the model unless
  New body is on. Switching the pattern type keeps the Features or
  Bodies field picking.
- New fillets/chamfers start with an empty edge list and stay inert until
  edges are picked (a whole-body default would make every pickable edge
  self-referential).
- Fillet and Chamfer keep their preview on while the Edges field picks
  (`PickField::hides_preview`), like Fusion (and a Hole while Centers or
  References picks): each pick or unpick shows the
  result with its green and red volumes. Their edges pick on the model
  before the draft (`ModelCache::before_draft_tracked`, `BeforeDraftNode`),
  so the preview's own edges never pick and an edge the preview rounded
  away or covers still hovers and picks where it was. That model is the
  part's built entry for a new last step, else a build of its own that
  starts once the preview build landed and resumes its walk, and both it
  and its mesh come in the background like the shown model. Until they
  land, picks use the model on screen. Hovered and picked edges draw from
  that model too, faded where the preview hides them. Undo and Redo in the
  dialog keep the preview on.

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
- **`replay-check`**: Tests only, the baseline projects replay to the saved data
  recorded natively, each floating point number within 1e-6 of its size
  (within 1e-6 below a size of 1) and everything else exactly, on every
  platform and on the web (`cargo make test-wasm`)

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
