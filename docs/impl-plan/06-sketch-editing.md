# Phase 6: Sketch Editing in the Viewport

**Goal:** A usable sketch mode: enter a sketch, draw lines/rectangles/circles/arcs with
snapping and automatic constraints, drag points with live solving, add constraints and
dimensions, see regions shaded, and leave sketch mode. All edits flow through the normal
transaction system, so they are undoable and collaboration-safe.

**Depends on:** 3 (solver + data model), 4 (regions), 5 (picking, plugin-state accessor,
overlay rendering patterns).

**Data-flow design (the one piece of new plumbing):**
- **App → plugin:** sketch-mode state that other systems must see (which sketch is being
  edited, which tool is active) lives in `modeling-module`'s `SessionData`. The app
  commits session transactions; scene nodes read them through the project view. This is
  the first real use of `SessionData` and follows the module system's intent.
- **Plugin → app:** user gestures produce `SketchChange`s inside the update node, which
  cannot commit project changes. They accumulate in the plugin's `ModelingViewportState`
  (`pending_changes`), and the app drains them on its existing 20 ms tick and commits
  them through a `ChangeBuilder`. Latency is one tick, imperceptible.

**File structure:**
- Modify: `crates/modeling-module/src/session_data.rs` (real session data)
- Modify: `crates/viewport/src/pipeline.rs`, `src/lib.rs` (`with_plugin_state_mut`)
- Create: `crates/modeling-workspace/src/viewport/sketch_mode.rs` (tool state machines,
  plane math, snapping: pure logic)
- Modify: `crates/modeling-workspace/src/viewport/scene_nodes.rs` (sketch overlay node,
  update-node routing), `rendering.rs` (overlay drawing), `state.rs`, `camera.rs`
- Modify: `crates/cadara/src/lib.rs` (toolbar, commit loop)
- Tests: `crates/modeling-workspace/tests/sketch_mode.rs`,
  extend `crates/modeling-module/tests/` for session data

---

### Task 6.1: Session data for sketch mode

**Goal:** `SessionData` carries the editing context.

**Files:** `crates/modeling-module/src/session_data.rs`; new test
`crates/modeling-module/tests/session.rs`.

**Steps:**

- [ ] Replace the empty struct:

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchTool {
    #[default]
    Select,
    Line,
    Rectangle,
    Circle,
    Arc,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    /// Sketch step currently being edited, `None` in model mode.
    pub active_sketch: Option<Uuid>,
    pub active_tool: SketchTool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
}
```

  `apply` is a trivial match (`LeaveSketch` also resets the tool to `Select`).
  `undo_history_name` returns short labels (session data is not undo-tracked, but the
  trait requires it).

- [ ] Test: apply each transaction, assert fields; `LeaveSketch` resets the tool.

**Verify:** `cargo nextest run -p modeling-module session` then `cargo make verify`

**Commit:** ``feat(modeling-module): add sketch editing session state``

---

### Task 6.2: Plugin-to-app change channel and toolbar

**Goal:** The app drains sketch changes from the plugin state and commits them; a
minimal toolbar switches tools and enters/leaves sketch mode.

**Files:** `crates/viewport/src/pipeline.rs` + `src/lib.rs`,
`crates/computegraph/src/lib.rs` (maybe), `crates/modeling-workspace/src/viewport/state.rs`,
`crates/cadara/src/lib.rs`.

**Steps:**

- [ ] Mutable plugin-state access, mirroring task 5.3's read accessor:

```rust
// crates/viewport/src/lib.rs
impl ViewportState {
    /// Runs `f` on the plugin state. `None` before the first update or on type
    /// mismatch.
    pub fn with_plugin_state_mut<T: 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R>;
}
```

  Route through `ViewportPipelineState` using `SendSyncAny::as_mut_any` (already
  present in `crates/computegraph/src/lib.rs`).

- [ ] `ModelingViewportState` gains:

```rust
/// Sketch transactions produced by viewport gestures, drained by the app.
/// Each change is stamped with the sketch step it was produced for (read from
/// session data at gesture time), so a sketch switch between gesture and drain
/// cannot misapply changes.
pub pending_changes: Vec<(Uuid, modeling_module::operation::sketch::SketchChange)>,
```

- [ ] App commit loop in `App::update` (`Message::Tick` arm), **before** the viewport
  redraw call:

```rust
let drained = self.viewport.state
    .with_plugin_state_mut(|s: &mut ModelingViewportState| std::mem::take(&mut s.pending_changes))
    .unwrap_or_default();
if !drained.is_empty() {
    let data = self.project_view.open_data_by_id::<ModelingModule>(self.data_uuid).unwrap();
    let mut cb = project::ChangeBuilder::from(&data);
    for (sketch_id, change) in drained {
        data.apply_persistent(
            ModelingTransaction::EditSketch { step_id: sketch_id, change }, &mut cb);
    }
    self.project.apply_changes(cb, &self.reg).unwrap();
    self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
}
```

  Remove the demo depth animation from the tick handler in the same commit (keep the
  tick subscription itself: it drives redraws and this drain loop; see the comment in
  the file explaining why).

- [ ] Toolbar (in `App::view`): an `iced::widget::row` above the viewport with:
  - a `pick_list` of the sketch steps of the model (names from
    `data.persistent().steps()`), selecting one sends `Message::EnterSketch(step_id)`
  - buttons `Select | Line | Rect | Circle | Arc` sending `Message::SetTool(...)`,
    shown only in sketch mode
  - a `Finish sketch` button sending `Message::LeaveSketch`
  Each handler commits the corresponding `SessionChange` via
  `data.apply_session(change, &mut cb)` and refreshes the view like above. New
  `Message` variants replace the single `Tick`-only enum.

**Acceptance criteria:**
- [ ] Manual: toolbar shows, entering a sketch and switching tools round-trips (verify
      by logging session data in the update node once, then remove the log).
- [ ] The old auto-animation is gone; the box only changes on real edits.

**Verify:** `cargo run -p cadara` (manual), then `cargo make verify`

**Commit:** ``feat(cadara): add sketch toolbar and transaction drain loop``
(plus the separate computegraph commit if needed)

---

### Task 6.3: Sketch overlay rendering and camera alignment

**Goal:** In sketch mode the camera faces the plane orthographically and the sketch is
drawn: entities as lines, points as markers, regions shaded.

**Files:** `camera.rs`, `scene_nodes.rs`, `rendering.rs`, `viewport.rs`,
`sketch_mode.rs` (tessellation helpers).

**Steps:**

- [ ] Camera: add a projection mode.

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    Perspective { fov: f32 },
    /// World-space height of the visible area.
    Orthographic { height: f32 },
}
```

  `projection_matrix` matches on it (`Mat4::orthographic_rh(-w/2, w/2, -h/2, h/2,
  near, far)` with `w = height * aspect`). `move_forward` in ortho mode scales `height`
  by `1.0 - 0.1 * direction` instead of moving. `screen_ray` from task 5.2 already
  handles ortho (it inverts whatever matrix the camera produces), note that in a test.
  Add `Camera::align_to(plane: Plane)`: position on the plane normal at distance 5
  looking at the origin, ortho `height = 4.0`; and `Camera::default_perspective()`
  restoring the old defaults.

- [ ] Tessellation helpers in `sketch_mode.rs` (pure, 2D in, 3D out via the existing
  `lift`):

```rust
/// Polyline for one entity, 2D sketch coordinates. Circles/arcs use 64 segments.
#[must_use]
pub fn tessellate_entity(sketch: &Sketch, id: Uuid, overrides: &[(Uuid, Point2D)])
    -> Option<Vec<Point2D>>;
```

  `overrides` are preview positions (dragging, task 6.6); a point id in `overrides`
  replaces its stored position everywhere.

- [ ] New cached scene node `SketchOverlayNode { data_uuid }` (Recipe B) consuming
  `ProjectState`, output:

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct SketchDrawData {
    /// None when not in sketch mode (overlay hidden).
    pub sketch: Option<ActiveSketchDraw>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSketchDraw {
    pub step_id: Uuid,
    pub plane: Plane,
    pub sketch: Sketch,                       // cloned data for render-time tessellation
    pub region_meshes: Vec<RegionMesh>,       // triangles per region + boundary ids + probe hint
}
```

  It reads `session_data()` for `active_sketch`, finds the step, computes regions
  (`compute_regions`, treating an `Err` as no regions: the overlay simply shows
  none while the sketch is broken) and meshes each region face
  (`face.mesh_mapped(0.05)`, flatten). `RegionMesh` stores vertices/indices plus the
  region's `boundary` ids. `PartialEq` derives from the contained data (cheap: sketch
  data is small).

- [ ] `RenderNode` gains the `SketchDrawData` input (wire in `viewport.rs`).
  `rendering.rs` draws, when `sketch.is_some()`:
  - region meshes translucent (`(0.4, 0.6, 0.9, 0.25)`, alpha blend state on a third
    pipeline reusing the face shader with a color uniform)
  - entity polylines via the line pipeline from task 5.4 (white in sketch mode)
  - points as 6 px screen-space crosses: two line segments per point, sized in world
    units as `6.0 * height / bounds.height` in ortho mode (fixed pixel size)
  - fixed points drawn thicker (a second cross rotated 45 degrees)
  Preview overrides come from `ModelingViewportState.drag_preview`
  (`Vec<(Uuid, Point2D)>`, added in this task, filled in 6.6): tessellate with them.
  In sketch mode, suppress hover/selection highlighting of the 3D model and dim the
  base mesh (draw with a darker uniform color).

- [ ] Entering/leaving sketch mode flips the camera: the update node detects the
  session `active_sketch` transition (compare with a `last_active_sketch` field it
  keeps in `ModelingViewportState`) and calls `align_to`/`default_perspective`. In
  sketch mode, right-drag rotation is disabled.

**Acceptance criteria:**
- [ ] Manual: entering the demo square sketch shows an orthographic top view with 4
      white lines, corner crosses, one shaded region. Leaving restores the 3D view.
- [ ] `cargo make verify` green (tessellation helpers get a unit-style integration
      test: 64-segment circle polyline endpoints close the loop; an override moves
      exactly the affected polylines).

**Verify:** `cargo nextest run -p modeling-workspace sketch_mode`, manual run,
`cargo make verify`

**Commit:** ``feat(modeling-workspace): render sketch overlay with orthographic sketch camera``

---

### Task 6.4: Plane mapping and snapping

**Goal:** Cursor → sketch-plane 2D point with snapping, pure and tested.

**Files:** `sketch_mode.rs`, tests `tests/sketch_mode.rs`.

**Steps:**

- [ ] Plane intersection (inverse of `lift` from `persistent_data.rs`; move `lift` into
  `operation/sketch.rs` as `pub fn lift(plane, p2d) -> (f64, f64, f64)` returning plain
  floats so both crates use one definition, occara `Point` built at call sites):

```rust
/// Ray-plane intersection in sketch coordinates. None when parallel.
#[must_use]
pub fn cursor_on_plane(ray: &Ray, plane: Plane) -> Option<Point2D>;
```

  The three planes pass through the origin with normals z/x/y; solve
  `t = -dot(n, origin) / dot(n, dir)`, require `t > 0`, drop the normal coordinate to
  get 2D (inverse of `lift`'s coordinate placement).

- [ ] Snapping:

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum Snap {
    /// Snapped onto an existing point: auto-coincident on commit.
    Point(Uuid, Point2D),
    /// Snapped onto an entity curve: auto point-on-entity on commit.
    OnEntity(Uuid, Point2D),
    Free(Point2D),
}

/// `px_per_world`: pixels per world unit (from camera height and bounds), point
/// snap radius 10 px, entity snap radius 6 px. Points win over entities.
#[must_use]
pub fn snap(sketch: &Sketch, cursor: Point2D, px_per_world: f64) -> Snap;
```

  Distance to a line entity = point-to-segment; to a circle = `|dist_to_center - r|`;
  to an arc, additionally require the angle within the ccw sweep. Nearest candidate
  within its radius wins.

- [ ] Tests: exact-hit snapping, radius boundary (11 px away → `Free`), point beats
  entity when both within range, `cursor_on_plane` round-trips `lift` for all three
  planes.

**Verify:** `cargo nextest run -p modeling-workspace sketch_mode` then `cargo make verify`

**Commit:** ``feat(modeling-workspace): add sketch plane mapping and snapping``

---

### Task 6.5: Drawing tools

**Goal:** Line/Rectangle/Circle/Arc tools that turn clicks into transactions, with
auto-constraints.

**Files:** `sketch_mode.rs` (state machine), `scene_nodes.rs` (routing events to it),
`rendering.rs` (rubber-band preview), tests `tests/sketch_mode.rs`.

**Steps:**

- [ ] Tool state machine, pure (event in, transactions out), stored in
  `ModelingViewportState`:

```rust
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolState {
    /// Clicks accumulated toward the current shape (sketch coords + snap info).
    pub pending: Vec<Snap>,
    /// Live preview geometry for the renderer (rubber band).
    pub preview: Vec<Point2D>,
}

pub struct ToolOutput {
    pub changes: Vec<SketchChange>,
    /// True when the shape completed and pending was reset.
    pub committed: bool,
}

/// Feed one primary click into the active tool.
#[must_use]
pub fn tool_click(tool: SketchTool, state: &mut ToolState, snap: Snap, sketch: &Sketch)
    -> ToolOutput;
/// Update the rubber-band preview for the current cursor position.
pub fn tool_hover(tool: SketchTool, state: &mut ToolState, snap: &Snap);
```

  Behavior per tool (`new_point(snap)` = `AddPoint` with a fresh `Uuid` at the snap
  position; when `Snap::Point`, reuse the existing id and emit no `AddPoint`; when
  `Snap::OnEntity`, also emit `AddConstraint(PointOnEntity)`):
  - **Line:** first click stores the start; each further click emits the end point +
    `AddEntity(Line)` and *chains* (the end becomes the next start). `Escape`
    (handled in the update node) or tool switch clears `pending`.
    Auto-constraint: if the two points are within 3 degrees of horizontal emit
    `AddConstraint(Horizontal)`, within 3 degrees of vertical `Vertical`.
  - **Rectangle:** two clicks (opposite corners) emit 4 points, 4 lines, 2 `Horizontal`,
    2 `Vertical` constraints (corner points shared between adjacent lines).
  - **Circle:** click center, click rim: `AddPoint(center)`, `AddEntity(Circle)` with
    `radius = distance`.
  - **Arc:** three clicks (start, end, point-on-arc): compute the center from the three
    points (circumcenter formula, degenerate/collinear input resets the tool with no
    changes), emit center + start + end points and `AddEntity(Arc)`; flip start/end if
    needed so the ccw sweep passes through the third click.
  All fresh `Uuid`s come from `Uuid::new_v4()` inside the state machine; this runs
  UI-side only, determinism is not required here (the resulting transactions carry the
  ids).

- [ ] Update-node routing: in sketch mode, left click release (no drag) maps cursor →
  `cursor_on_plane` → `snap` → `tool_click`; append `output.changes` to
  `pending_changes`, each stamped with the active sketch id. `CursorMoved` calls `tool_hover`. `Escape` clears `ToolState`.
  Caution: the shader widget never takes keyboard focus, so iced may not deliver key
  events to the update node at all. If Escape does not arrive, handle it with an
  app-level `iced::keyboard::on_key_press` subscription that clears the tool state
  through `with_plugin_state_mut` (task 7.5 adds that subscription anyway). The
  renderer draws `ToolState::preview` as a plain thin polyline.

- [ ] Tests (pure, no viewport): line chain of 3 clicks yields 3 `AddPoint` + 2
  `AddEntity` and shares the middle point id; snapping the final click onto the first
  point closes a triangle with a reused id and no duplicate `AddPoint`; rectangle emits
  the 12 expected changes with shared corner ids; near-horizontal line gets the
  `Horizontal` constraint; arc from three known points yields a center within `1e-9`
  of the analytic circumcenter. Apply the emitted changes to a `Sketch` via
  `apply_change` and assert the sketch state (this doubles as an end-to-end check that
  emitted transactions are well-formed).

**Acceptance criteria:**
- [ ] Manual: drawing a closed profile in the running app produces a shaded region once
      closed, and `Finish sketch` + an extrude step (still created in code) builds it.
- [ ] All state-machine tests green.

**Verify:** `cargo nextest run -p modeling-workspace` then `cargo make verify`

**Commit:** ``feat(modeling-workspace): add sketch drawing tools``

---

### Task 6.6: Select, drag, constraints, dimensions

**Goal:** The Select tool moves geometry with live solving and applies constraints from
toolbar buttons; dimensional constraints are editable.

**Files:** `sketch_mode.rs`, `scene_nodes.rs`, `state.rs`, `crates/cadara/src/lib.rs`
(constraint buttons + value field), tests `tests/sketch_mode.rs`.

**Steps:**

- [ ] Sketch-mode selection in `ModelingViewportState`:
  `sketch_selection: Vec<SketchPick>` with

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SketchPick { Point(Uuid), Entity(Uuid) }
```

  Select-tool click uses `snap` (a `Snap::Point` picks the point, `OnEntity` picks the
  entity, `Free` clears). Render selected geometry in the accent color.

- [ ] Dragging (Select tool, press on a point, move, release):
  - on press over a point: remember `drag_point = Some(id)`
  - on move: `solve_sketch(&sketch, Some((id, cursor_pos)))` (task 3.5); write the
    solved positions into `ModelingViewportState.drag_preview` (renderer already
    consumes it, task 6.3); do **not** emit transactions yet
  - on release: emit one `MovePoint` per solved position that differs from the stored
    one by more than `1e-12`, clear `drag_preview`. One drag = one batch of
    transactions = clean undo.
  - a drag with `SolveStatus::Inconsistent` keeps the preview at the last converged
    result (drop the failing solve's output).

- [ ] Constraint buttons (app toolbar, enabled by current selection shape, read via
  `plugin_state`): Coincident (2 points), Horizontal/Vertical (1 line), Parallel /
  Perpendicular / EqualLength (2 lines), Tangent (line+circle/arc or 2 circles),
  Distance (2 points, opens the value field pre-filled with the current distance),
  Radius (1 circle/arc). Pressing one commits the `AddConstraint` directly in the app
  (it has everything it needs, no need to route through `pending_changes`), then runs
  `solve_sketch(None)` on the *new* sketch state and commits resulting `MovePoint`s in
  the same `ChangeBuilder` so the geometry immediately satisfies the new constraint.
  A non-converging solve skips the `MovePoint`s and shows the conflict state (below).

- [ ] Status line (app, under the toolbar): after each sketch commit run
  `solve_sketch(None)` and display `analyze()`:
  "Under-constrained (N degrees of freedom)" / "Fully constrained" / "Redundant
  constraints" / "Conflicting constraints" (from `SolveStatus::Inconsistent`).

- [ ] Dimension editing: selecting a single dimensional constraint in a small
  constraint list widget (app side panel listing `sketch.constraints` with type +
  value) shows a text input; submitting parses `f64` and commits
  `SetConstraintValue` + re-solve + `MovePoint`s as above.

- [ ] Tests: drag state machine (press/move/release with a stub solver call on the
  square sketch) emits `MovePoint` only on release and preserves constraint
  satisfaction (`solve_sketch` on the result converges with residual `< 1e-8`);
  constraint-button flow on two free points + Distance(2.0) moves them 2.0 apart.

**Acceptance criteria:**
- [ ] Manual end-to-end: draw a rectangle, add a Distance dimension, drag a corner
      (rectangle stays rectangular), edit the dimension value, finish sketch, and the
      extruded model updates. Fillet from phase 2 still lands on its edge afterwards
      (run the demo project with the fillet step).
- [ ] All new tests green.

**Verify:** `cargo nextest run -p modeling-workspace && cargo nextest run -p modeling-module`
then `cargo make verify`, plus the manual walkthrough reported in the task summary.

**Commit:** ``feat(modeling-workspace): add sketch selection, dragging and constraint editing``

---

## Phase exit criteria

- [ ] The manual walkthrough in task 6.6 works end to end.
- [ ] Everything the user draws goes through `SketchChange` transactions (searchable:
      the update node never mutates `Sketch` directly).
- [ ] The `workspace` crate's `Tool`/`Toolgroup` stubs are still untouched: the toolbar
      is app-local until a second workspace exists (deliberate, note kept in
      `crates/workspace/src/lib.rs` docs).
