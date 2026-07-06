# Phase 5: Viewport Picking and Selection

**Goal:** The user can hover and click faces and edges of the model. Picks resolve to
`TopoName`s (phase 2), selection is visible (highlight), and the application can read the
current selection. This is the input path for "fillet these edges" and "extrude that
region" UIs.

**Depends on:** 1 (mapped meshing), 2 (`BuiltModel`, names).

**Design decisions:**
- **CPU ray casting** (Möller-Trumbore over per-face triangle spans). No GPU readback,
  identical behavior on native and WASM, trivially testable.
- **Selection lives in the plugin's `ViewportState`**, not in project data. The
  application reads it through a new typed accessor on the viewport state (the
  architecture already stores plugin state as `Box<dyn SendSyncAny>`). Project-level
  shared selection (SessionData/SharedData) can come later for collaboration; nothing
  here blocks it.
- Hover recomputes at most once per `CursorMoved` event and only when no mouse button
  is down (camera dragging must stay cheap).

**File structure:**
- Modify: `crates/modeling-workspace/src/viewport/scene_nodes.rs` (`ModelNode` →
  `BuiltModel`, `MeshingNode` → `RichMesh`, `UpdateStateNode` picking,
  `RenderNode` highlight input)
- Create: `crates/modeling-workspace/src/viewport/picking.rs` (pure math + pick logic)
- Modify: `crates/modeling-workspace/src/viewport/state.rs` (selection fields),
  `crates/modeling-workspace/src/viewport/rendering.rs` (highlight + edge drawing),
  `crates/modeling-workspace/src/viewport.rs` (graph wiring)
- Modify: `crates/viewport/src/lib.rs` + `src/pipeline.rs` (typed plugin-state accessor)
- Test: `crates/modeling-workspace/tests/picking.rs` (new; the crate has no tests yet,
  create the directory)

---

### Task 5.1: Rich mesh through the scene graph

**Goal:** Meshes carry face/edge identity.

**Files:** `scene_nodes.rs`, `rendering.rs`, `viewport.rs` (wiring only).

**Steps:**

- [x] `ModelNode` returns `modeling_module::persistent_data::BuiltModel` instead of
  `Shape` (still `#[node(ModelNode -> !)]`, uncached: `BuiltModel` has no `PartialEq`,
  the tracked project view already limits recomputation to actual data changes).

- [x] `MeshingNode` consumes `&BuiltModel` and produces:

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct RichMesh {
    pub mesh: MeshData, // existing struct (vertices, indices, id)
    /// Triangle index spans per face, aligned with `names`.
    pub faces: Vec<PickableFace>,
    pub edges: Vec<PickableEdge>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableFace {
    pub name: modeling_module::topo::TopoName,
    pub fingerprint: modeling_module::topo::Fingerprint,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableEdge {
    pub name: modeling_module::topo::TopoName,
    pub fingerprint: modeling_module::topo::Fingerprint,
    pub polyline: Vec<glam::Vec3>,
}
```

  Implementation: `built.shape.mesh_mapped(0.01)`; zip `face_spans()` with
  `built.shape.faces()` (ordering invariant from task 1.4), look each face up with
  `built.names.name_of(&Shape::from_face(&face))`, and record its fingerprint via
  `NameRegistry::fingerprint`; same for edges. A face or edge with
  no semantic name, or with `NameTag::UnnamedDiagnostic`, is not pickable and increments
  a debug counter in `RichMesh`. Tests assert the count is zero for supported feature
  chains. `PartialEq` piggybacks on `mesh.id` equality via the existing `MeshData`
  semantics (derive is fine: names and spans are cheap to compare, `MeshData` already
  compares by content/id).

- [x] `RenderNode` takes `&RichMesh` (adjust the connection in `viewport.rs`) and passes
  it through to `RenderPrimitive` unchanged for now (highlighting is task 5.4). Fix
  `MeshingNode`'s output consumers accordingly; app must still render the box.

**Acceptance criteria:**
- [x] App renders as before (`cargo run -p cadara`).
- [x] New integration test `crates/modeling-workspace/tests/picking.rs::rich_mesh_names_faces`:
  build the demo project state (square sketch + extrude, reuse the setup code from
  `crates/cadara/src/lib.rs::new` reduced to project + data creation), run
  `PersistentData::build()`, mesh it the way `MeshingNode` does (factor the zip logic
  into a free `pub fn rich_mesh(built: &BuiltModel) -> RichMesh` in `scene_nodes.rs` so
  the test calls it directly), assert: 6 faces and 12 edges, every face and edge is
  pickable, the unnamed-debug counter is zero, no pickable name contains
  `NameTag::UnnamedDiagnostic`, the two cap names (`ExtrudeCap { side: Start/End }`)
  are present, and the edges split into 4 `ExtrudeSpineEdge` and 8 `ExtrudeCapEdge`
  names.

**Verify:** `cargo nextest run -p modeling-workspace` then `cargo make verify`

**Commit:** ``feat(modeling-workspace): carry topological names through meshing``

---

### Task 5.2: Ray casting math

**Goal:** Pure, tested picking functions.

**Files:** create `crates/modeling-workspace/src/viewport/picking.rs`; extend
`tests/picking.rs`.

**Steps:**

- [x] Ray construction (`Camera` uses `Mat4::perspective_rh`, wgpu 0..1 depth):

```rust
use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3, // normalized
}

#[must_use]
pub fn screen_ray(camera: &Camera, cursor: iced::Point, bounds: iced::Rectangle) -> Ray {
    let ndc_x = 2.0 * (cursor.x - bounds.x) / bounds.width - 1.0;
    let ndc_y = 1.0 - 2.0 * (cursor.y - bounds.y) / bounds.height;
    let inv = camera.view_projection_matrix().inverse();
    let near = inv.project_point3(Vec3::new(ndc_x, ndc_y, 0.0));
    let far = inv.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
    Ray { origin: near, dir: (far - near).normalize() }
}
```

- [x] Möller-Trumbore (implement exactly, epsilon `1e-9`, backface culling **off**):

```rust
/// Distance `t` along the ray to the triangle, `None` when missed.
#[must_use]
pub fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 { return None; }
    let inv_det = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inv_det;
    if !(0.0..=1.0).contains(&u) { return None; }
    let q = s.cross(e1);
    let v = ray.dir.dot(q) * inv_det;
    if v < 0.0 || u + v > 1.0 { return None; }
    let t = e2.dot(q) * inv_det;
    (t > 1e-6).then_some(t)
}
```

- [x] Pick over a `RichMesh`:

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct PickHit {
    pub name: TopoName,
    pub kind: SubshapeKind,
    /// Fingerprint of the specific pickable (fragment) that was hit.
    pub fingerprint: Fingerprint,
    /// Ray parameter of the hit (world distance).
    pub t: f32,
}

/// Nearest face hit, then edge override: an edge wins when its screen-space
/// distance to the cursor is below `edge_px` (6.0) and it is not hidden behind
/// the face hit (its depth is within `depth_slack` (1e-3 * t) of or in front of it).
#[must_use]
pub fn pick(
    mesh: &RichMesh,
    camera: &Camera,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<PickHit>;
```

  Implementation order:
  1. Face pass: for every `PickableFace`, iterate its triangles
     (`mesh.mesh.indices[start..start + count]` in steps of 3), keep the smallest `t`.
  2. Edge pass: project every polyline point with
     `camera.view_projection_matrix().project_point3(p)`, map NDC to pixels using
     `bounds` (inverse of the mapping in `screen_ray`, skip points with `w <= 0`,
     which after `project_point3` show up as `z` outside `0.0..=1.0`; also compute the
     point's world distance to `ray.origin` for the depth check). For each segment,
     2D point-to-segment distance to the cursor. Track the best edge (smallest screen
     distance).
  3. Combine per the doc comment. Ties inside one kind resolve by smaller `t` /
     smaller distance; diagnostic-only topology never enters the pickable lists.

- [x] **Tests** (pure math, no GPU): put the camera at `(0.5, 0.5, 5)` looking down
  `-Z` at the demo box (`yaw = -FRAC_PI_2`... derive from `Camera::front`:
  `front = (cos yaw cos pitch, sin pitch, sin yaw cos pitch)`, so `yaw = -PI/2,
  pitch = 0` gives `(0,0,-1)`; set `aspect = 1.0`), `bounds = 800x800 at (0,0)`.
  - `screen_ray` through the exact center points along `front` (within `1e-4`).
  - `ray_triangle`: analytic hit on a unit triangle at known `t`; miss outside; parallel
    ray → `None`.
  - `pick` at the viewport center returns the `ExtrudeCap { side: End }` cap of the box
    (the face nearest the camera); `pick` at a pixel over the box's top-right vertical
    silhouette edge returns that `ExtrudeSpineEdge` name; `pick` in a corner of the
    viewport (empty space) returns `None`.

**Acceptance criteria:**
- [x] All picking math tests green without a window or GPU.

**Verify:** `cargo nextest run -p modeling-workspace picking` then `cargo make verify`

**Commit:** ``feat(modeling-workspace): add CPU ray picking``

---

### Task 5.3: Hover and selection state

**Goal:** Mouse interaction drives hover/selection in `ViewportState`; the app can read
it.

**Files:** `state.rs`, `scene_nodes.rs` (`UpdateStateNode`), `viewport.rs` (wire mesh
into the update node), `crates/viewport/src/lib.rs` + `src/pipeline.rs` (accessor).

**Steps:**

- [x] Extend the plugin state (`state.rs`):

```rust
#[derive(Default, Clone, Debug, PartialEq)]
pub struct ViewportState {
    pub l_button_pressed: bool,
    pub r_button_pressed: bool,
    pub cursor_position: iced::Point,
    pub camera: Camera,
    pub hovered: Option<TopoName>,
    pub selected: BTreeSet<SelectedPick>,
    /// True while the left button moved between press and release
    /// (drag = camera, click = pick).
    pub dragging: bool,
}
```

  with

```rust
/// One selected pickable: the semantic name plus the picked fragment's
/// fingerprint, enough to build a `TopoRef` later without re-querying the mesh.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SelectedPick {
    pub name: TopoName,
    pub kind: SubshapeKind,
    pub fingerprint: Fingerprint,
}
```

  (`TopoName` and `Fingerprint` got `Ord` in task 2.1.)

  Display selection is keyed by semantic name: toggling inserts a `SelectedPick`
  built from the hit, or removes the existing entry with the same name, and
  highlighting matches every live fragment of a selected name. The stored
  fingerprint lets task 7.2 build a `TopoRef` with `RefSelector::Single` that
  re-resolves to the specific picked fragment. `RefSelector::All` is only ever
  created deliberately (for example pattern instances in phase 8), never from a
  plain click.

- [x] `UpdateStateNode` gains a `mesh: &RichMesh` input (connect
  `meshing_node.output()` to it in `viewport.rs`; one output may feed several
  consumers). Event handling changes:
  - `CursorMoved` with a button down: existing camera logic, set `dragging = true`.
  - `CursorMoved` with no button down: `state.hovered = pick(...).map(|h| h.name)`,
    using `event.bounds` from `ViewportEvent`.
  - `ButtonPressed(Left)`: record position, `dragging = false`.
  - `ButtonReleased(Left)`: if `!dragging`: pick; on `Some(hit)` toggle it in
    `selected` (insert a `SelectedPick` from the hit, or remove the existing entry
    with the same name); on `None` clear `selected`.
    Modifier-key additive selection is deferred until keyboard state is tracked
    (iced supplies `keyboard::Event`s; not this task).

- [x] Typed plugin-state accessor in the viewport crate:

```rust
// crates/viewport/src/lib.rs
impl ViewportState {
    /// Returns a clone of the plugin state, `None` before the first update or on
    /// a type mismatch.
    #[must_use]
    pub fn plugin_state<T: Clone + 'static>(&self) -> Option<T> {
        let guard = self.state.lock().unwrap();
        guard.plugin_state()
    }
}
// crates/viewport/src/pipeline.rs
impl ViewportPipelineState {
    #[must_use]
    pub fn plugin_state<T: Clone + 'static>(&self) -> Option<T> {
        self.state.as_ref()?.as_any().downcast_ref::<T>().cloned()
    }
}
```

  Today the `shader::Program` impl in `crates/viewport/src/lib.rs` declares
  `type State = ViewportState`, so the shader widget owns the state and the app
  cannot reach it. Refactor: make `viewport::Viewport` hold the state itself
  (`pub state: ViewportState`) and implement `shader::Program` with
  `type State = ()`, using `self.state` (it is `Arc<Mutex<...>>` and
  interior-mutable, and `update`/`draw` take `&self`, so a field works). The app
  owns `Viewport` (`self.viewport`), so
  `self.viewport.state.plugin_state::<ModelingViewportState>()` now works. This
  refactor touches only `crates/viewport/src/lib.rs` internals (`Program` impl +
  `ShaderPrimitive` already clones the state wrapper).

- [x] Name collision warning: `viewport::ViewportState` (pipeline wrapper) and
  modeling-workspace's plugin `ViewportState` are different types. Rename the plugin
  one to `ModelingViewportState` in this task to keep the accessor call sites readable
  (mechanical rename inside `modeling-workspace`).

**Acceptance criteria:**
- [x] Running the app: moving the mouse over the box and clicking runs without panics;
      camera orbit/pan/zoom still work (drag vs click distinction).
- [x] Integration test `tests/picking.rs::click_toggles_selection`: drive
      `UpdateStateNode::run` directly (construct the node, feed a synthetic
      `ViewportEvent` press + release at a cursor over the box center with a known
      state/mesh/project) and assert the cap name lands in `selected`; a second
      press+release removes it.

**Verify:** `cargo nextest run -p modeling-workspace` then `cargo make verify`

**Commit:** ``feat(modeling-workspace): add hover and click selection``

---

### Task 5.4: Highlight rendering

**Goal:** Hovered and selected topology is visibly distinct: faces tinted, edges drawn.

**Files:** `rendering.rs`, `scene_nodes.rs` (`RenderNode` passes state through, it
already receives `&ModelingViewportState`).

**Steps:**

- [ ] Extend `RenderPrimitive` to carry `mesh: RichMesh` (it already carries the state,
  which holds `hovered`/`selected`).

- [ ] Edge drawing: build a line-list vertex buffer from every `PickableEdge` polyline
  (consecutive point pairs). Add a second `wgpu::RenderPipeline` in `RenderPipeline`
  (same shader file, new entry points) with
  `PrimitiveTopology::LineList` and a color uniform. Draw all edges dark gray, then
  selected/hovered edges again in accent color with
  `depth_compare: LessEqual` and a small depth bias
  (`DepthBiasState { constant: -2, ..Default::default() }`) so they read over faces.

- [ ] Face highlight: draw call per highlighted face using its index span
  (`render_pass.draw_indexed(start..start + count, 0, 0..1)`) with the highlight
  pipeline (same vertex layout, fragment color from a uniform: hover color vs selected
  color). Rebuild nothing per frame: buffers change only when `mesh.id` changes;
  highlight spans are just extra draw calls. Copy the existing buffer-caching pattern
  (`MeshBuffers`, compared by `mesh.id`).

- [ ] Colors (hardcoded constants in `rendering.rs`): base `0.55 gray`, hover
  `(0.35, 0.55, 0.85)`, selected `(0.95, 0.60, 0.15)`, edges `(0.15, 0.15, 0.15)`.

**Acceptance criteria:**
- [ ] Manual check (`cargo run -p cadara`): edges visible on the box, hovering tints a
      face, clicking keeps it tinted in the selected color, clicking empty space clears.
      Report what you see; screenshot if the environment allows.
- [ ] `cargo make verify` green (rendering has no headless test harness in this repo,
      correctness here is visual; picking logic itself is covered by 5.2/5.3 tests).

**Verify:** `cargo make verify` and a manual run description.

**Commit:** ``feat(modeling-workspace): render hover and selection highlights``

---

## Phase exit criteria

- [ ] Clicking the model selects real `TopoName`s readable by the application via
      `viewport.state.plugin_state::<ModelingViewportState>()`.
- [ ] Selection survives camera motion and re-tessellation (names, not triangle ids).
