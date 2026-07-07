# Phase 8: Small-Part Modeling Features

**Goal:** Move from MVP CAD to practical small non-assembly part modeling. After this
phase a user can make common mechanical parts without touching Rust: sketch on useful
planes, project existing edges, trim sketches, extrude to meaningful end conditions,
create chamfers/holes/shells/revolved/swept/lofted features, mirror or pattern features,
repair broken references, and export STEP.

**Depends on:** phases 1 to 7.

**Global rule:** every feature in this phase is a topology transformer. Its task must
define:
- inputs: named faces/edges/regions/planes it consumes
- outputs: semantic names for every face/edge/vertex it creates that the UI can pick
- propagation: how existing names are remapped through the kernel operation
- ambiguity: whether a reference selects all live fragments or one fragment
- failure: which `StepError` is reported when a reference dies

`NameTag::UnnamedDiagnostic` is never a valid persisted UI pick.

---

### Task 8.1: Required STEP export

**Goal:** Export the current body as `.step` for use in external CAD/CAM tools.

**Files:** occara Recipe A layers, `crates/opencascade-sys` build configuration,
`crates/cadara/src/lib.rs` (Export button), tests in `crates/occara/tests/export.rs`.

**Prerequisite:** If `STEPControl_Writer.hxx` is not produced by the vendored OCCT build,
enable the DataExchange/STEP module in `opencascade-sys` and add the needed STEP toolkits
(`TKDESTEP` or `TKSTEP` plus dependencies, follow CMake/linker errors) to the link list.
If this increases WASM size too much, gate export behind `#[cfg(not(target_arch =
"wasm32"))]`; native export is still required.

**API:**

```cpp
bool Shape_write_step(const Shape &s, const std::string &path);
```

```rust
impl Shape {
    /// Exports this shape as a STEP file.
    ///
    /// # Errors
    /// Returns [`StepExportError`] when OCCT cannot transfer or write the shape.
    pub fn write_step(&self, path: &str) -> Result<(), StepExportError>;
}
```

**Tests:** export the unit box, assert the file exists, is > 1 KB, and starts with
`ISO-10303-21`. Manual: open in an external viewer if one is available and record the
result.

**Verify:** `cargo nextest run -p occara export`, `cargo make verify`, and
`cargo make test-wasm` if the OCCT link list changed.

**Commit:** ``feat(occara,cadara): export STEP files``

---

### Task 8.2: Datum, offset, and face sketch planes

**Goal:** Sketches can be placed on useful work planes, not only the global XY/YZ/XZ
planes.

**Files:** `crates/modeling-module/src/operation/sketch.rs`,
`crates/modeling-module/src/operation/datum.rs` (new), `persistent_data.rs`,
`crates/modeling-workspace/src/viewport/sketch_mode.rs`, UI parameter panels.

**Data model:**

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchPlane {
    World(Plane),
    Offset { base: Plane, distance: f64 },
    Datum(Uuid),
    Face { reference: TopoRef, frame_hint: PlaneFrame },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlaneFrame {
    /// Sketch origin, recorded at pick time. Projected onto the resolved face
    /// plane on every rebuild so sketch coordinates stay put when the face
    /// moves or grows.
    pub origin_hint: [f64; 3],
    /// Preferred sketch X direction. Repaired by projection when possible.
    pub x_hint: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatumPlane {
    pub base: SketchPlane,
    pub offset: f64,
}
```

`Sketch { plane: Plane }` becomes `Sketch { plane: SketchPlane }`. The walk resolves a
`SketchPlane` to a world-space plane transform before lifting sketch coordinates.

**Topology/reference behavior:**
- A face sketch plane stores a `TopoRef` with selector `Single` and adjacency/fingerprint.
- Resolved frame: normal from the face surface, origin = `origin_hint` projected onto
  the face plane, x = `x_hint` projected onto the plane and normalized (fall back to
  any perpendicular of the normal when near-parallel), y = normal cross x.
- If the face splits, the selector chooses the matching fragment; ambiguity reports
  `"A sketch plane face reference could not be resolved after rebuilding."`
- Projected edges from task 8.8 depend on the same resolved plane transform.

**Tests:** sketch on offset XY; sketch on top face of an extruded box; edit the first
sketch height and assert the face sketch follows; delete/split the face until ambiguous
and assert a `StepError`.

**Verify:** `cargo nextest run -p modeling-module sketch_planes`, manual sketch-on-face
walkthrough, then `cargo make verify`.

**Commit:** ``feat(modeling-module,cadara): add datum and face sketch planes``

---

### Task 8.3: Better extrude end conditions

**Goal:** Extrudes support more than blind depth.

**Files:** `operation/extrude.rs`, `persistent_data.rs`, UI parameter panel, tests.

**Data model:**

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExtrudeExtent {
    Blind { depth: f64 },
    Symmetric { depth: f64 },
    TwoSides { start: f64, end: f64 },
    ThroughAll,
    UpToFace(TopoRef),
    UpToNext,
}
```

Replace `depth` + `direction` with `extent` after migration-free rewrite. `ThroughAll`
and `UpToNext` are allowed to use large temporary prisms at first, but the resulting
operation must still expose kernel history and named output topology.

**Tests:** blind remains compatible; symmetric names both sides semantically; up-to-face
tracks a moved target face; up-to-face reports a `StepError` when the target dies.

**Commit:** ``feat(modeling-module): add extrude end conditions``

---

### Task 8.4: Chamfer feature

**Goal:** Chamfer picked edges using the same stable-reference path as fillet.

**Files:** occara Recipe A layers (`BRepFilletAPI_MakeChamfer`), new
`operation/chamfer.rs`, `persistent_data.rs`, UI parameter panel, tests.

**Data model:**

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chamfer {
    pub distance: f64,
    pub target: ChamferTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChamferTarget {
    Edges(Vec<TopoRef>),
}
```

**Naming contract:**
- target edge name remains the parent
- chamfer face: `NameTag::ChamferFace`, parents `[target_edge]`
- chamfer boundary edges: `NameTag::ChamferBoundaryEdge { side }`, parents
  `[target_edge, adjacent_face]`
- no chamfer-created pickable topology may be diagnostic-only

**Tests:** chamfer an extrude edge; edit the source sketch and assert the chamfer follows;
delete the source edge and assert a `StepError`.

**Commit:** ``feat(modeling-module): add chamfer feature``

---

### Task 8.5: Hole feature

**Goal:** Common drilled holes without manually sketching circles and cut extrudes.

**Files:** new `operation/hole.rs`, occara wrappers if needed, walk/UI/tests.

**Data model:**

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub plane: SketchPlane,
    pub centers: Vec<Point2D>,
    pub kind: HoleKind,
    pub extent: ExtrudeExtent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoleKind {
    Simple { diameter: f64 },
    Counterbore { diameter: f64, bore_diameter: f64, bore_depth: f64 },
    Countersink { diameter: f64, sink_diameter: f64, angle: f64 },
}
```

**Naming contract:** cylindrical wall faces are named by hole center ordinal and kind;
rim edges are named against the parent face and hole center; generated cut fragments
remap existing topology through kernel history.

**Tests:** simple through hole, blind hole, counterbore, countersink, edit upstream face
plane, and reference failure.

**Commit:** ``feat(modeling-module): add hole feature``

---

### Task 8.6: Shell, revolve, sweep, and loft features

**Goal:** Add the next common solid operations for small parts.

**Files:** `operation/shell.rs`, `operation/revolve.rs`, `operation/sweep.rs`,
`operation/loft.rs`, occara wrappers as needed, UI/tests.

**Wrapper rule:** every occara wrapper these features touch must be fallible
(`Result` bridge functions following `FilletBuilder_build`). The existing
`ShellBuilder::build` and `Loft::build` are infallible-typed while the OCCT
algorithms throw, which aborts the process; convert them before first use here.

**Scope:**
- **Shell:** target faces are `TopoRef`s, thickness is a signed distance. Naming follows
  offset faces from parent faces and generated side faces from removed-face boundary
  edges.
- **Revolve:** selected profile regions revolve around a sketch line or datum axis.
  Start/end caps and side faces are named from profile regions/fragments.
- **Sweep:** one profile region along one path entity. Names combine profile fragments
  and path fragments.
- **Loft:** multiple profile regions in ordered sketches. Names combine section ordinal
  and matching profile fragments. Use `Loft::ensure_wire_compatibility` and report
  explicit errors when sections are incompatible.

**Tests:** one golden model per feature plus upstream sketch edit tests that assert
picked downstream refs still resolve.

**Commit:** split per feature:
- ``feat(modeling-module): add shell feature``
- ``feat(modeling-module): add revolve feature``
- ``feat(modeling-module): add sweep feature``
- ``feat(modeling-module): add loft feature``

---

### Task 8.7: Mirror and pattern features

**Goal:** Reuse geometry without manual duplication.

**Files:** new operation modules, occara transform/boolean wrappers if needed, UI/tests.

**Data model:**

```rust
pub enum AxisRef {
    Datum(Uuid),
    SketchLine { sketch: Uuid, entity: Uuid },
    Edge(TopoRef),
}

pub enum Pattern {
    Mirror { source_steps: Vec<Uuid>, plane: SketchPlane },
    Linear { source_steps: Vec<Uuid>, direction: [f64; 3], count: u32, spacing: f64 },
    Circular { source_steps: Vec<Uuid>, axis: AxisRef, count: u32, angle: f64 },
}
```

**Naming contract:** copied topology names include the source semantic name and pattern
instance index. Example: `PatternInstance { source: parent_name, index }`. A user can
fillet one patterned instance or all instances depending on `RefSelector`.
`TopoName` parent chains grow through instancing; keep the value-tree representation
and intern name nodes only if profiling shows it heavy.

**Tests:** linear pattern of holes, circular pattern of holes, mirror of a protrusion,
then edit the source sketch and assert all instances update.

**Commit:** ``feat(modeling-module): add mirror and pattern features``

---

### Task 8.8: Construction geometry, trim/extend, projected edges, and dimensions

**Goal:** Make sketches practical to author and constrain.

**Files:** `operation/sketch.rs`, `operation/sketch_solve.rs`, `profile.rs`,
`modeling-workspace/src/viewport/sketch_mode.rs`, UI/tests.

**Changes:**
- Add `construction: bool` to sketch entities. Construction entities participate in the
  solver and snapping but not in profile regions.
- Add `Projected` sketch entities:

```rust
pub enum SketchEntity {
    // existing variants...
    ProjectedEdge { reference: TopoRef },
}
```

- Add trim/extend commands in the sketch state machine. These modify sketch entities by
  splitting/deleting curve fragments in persistent `SketchChange`s.
- Draw dimensional constraints in the sketch viewport (distance, radius, angle) with
  editable labels. Values are plain `f64`; units and parameter expressions are
  intentionally out of scope.

**Tests:** construction rectangle constrains a circle but does not make a region;
projected top edge follows upstream box resize; trim two crossing lines into a closed
profile; extend line to another entity; edit a visible distance/radius/angle label and
assert the corresponding constraint value changes.

**Commit:** ``feat(modeling-workspace): add sketch construction and cleanup tools``

---

### Task 8.9: Reference repair UI

**Goal:** Broken references are visible and repairable, not just reported as errors.

**Files:** `BuiltModel`/`StepError` types, `cadara` feature tree/panels,
`modeling-workspace` pick modes.

**Data model:**

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepProblem {
    Error(StepError),
    RepairableReference {
        step: Uuid,
        transaction_hint: RepairTransactionHint,
        message: String,
    },
}
```

Each feature that resolves `TopoRef` or `RegionRef` reports enough context for the UI to
offer "reselect face/edge/region". The repair action commits the normal feature edit
transaction with the new reference.

**Tests:** delete a referenced fillet edge, see repairable problem, reselect another edge,
problem clears and feature rebuilds.

**Commit:** ``feat(cadara): add reference repair workflow``

---

### Task 8.10: Small-part regression suite

**Goal:** Keep real modeling workflows from regressing.

**Files:** `crates/modeling-module/tests/small_parts.rs`,
`crates/cadara/tests/persistence.rs`, optional checked-in STEP snapshots only if stable.

**Models to build in code:**
- mounting plate with four patterned counterbored holes and edge chamfers
- L-bracket with face sketch, cutout, fillets, and chamfers
- revolved shaft with grooves and chamfers
- shelled box with one removed face and rounded vertical edges
- overlapping-circle lens cut using multi-region selection

Each model test must:
- build without `StepError`
- assert mass is within a sensible tolerance
- pick at least one downstream `TopoRef`, edit an upstream sketch, rebuild, and assert it
  still resolves or fails explicitly when the semantic source was deleted
- round-trip through `.cadara` persistence

**Verify:** `cargo nextest run -p modeling-module small_parts`, `cargo make verify-all`.

**Commit:** ``test(modeling-module): add small-part modeling regressions``

---

## Phase exit criteria

- [x] STEP export works on native.
- [x] Sketches can be placed on global, offset, datum, and face planes.
- [x] Chamfer, hole, shell, revolve, sweep, loft, mirror, and pattern features are usable
      from the UI and have topology naming tests.
- [x] Sketches support construction geometry, projected edges, trim, extend, and visible
      editable dimensions. (Dimensions draw as leader lines in the viewport; the value
      labels are edited in the sketch panel, in-viewport text rendering is still open.)
- [x] Broken references can be repaired from the UI.
- [x] The small-part regression suite passes under `cargo make verify-all`.
