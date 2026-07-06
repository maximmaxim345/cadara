# Phase 4: Sketch Regions (Multi-Area Profiles)

**Goal:** A sketch's curves are decomposed into a deterministic 2D profile graph:
intersections split curves into fragments, fragments assemble into loops, loops define
enclosed regions, and every region carries stable identity. An extrude can target any
subset of those regions: "select multiple areas in a single sketch". Two overlapping
circles yield three selectable regions; a circle inside a rectangle yields the ring and
the disk.

**Depends on:** 1 (occara recipe layers, geometric queries), 2 (naming, `StepError`),
3 (entity-based sketches).

**Region identity decision (from README):** a stored region reference is the semantic
profile region id, a 2D probe point (where the user clicked), and the set of bounding
curve fragments at selection time. On rebuild, regions are recomputed and the reference
resolves by exact semantic region first, then by the rebuilt region containing the probe,
then by best boundary-fragment overlap; if that is ambiguous too, the step gets a
`StepError`.

**File structure:**
- Modify: occara Recipe A layers (face building from loops, point classification)
- Create: `crates/occara/tests/regions.rs`
- Create: `crates/modeling-module/src/profile.rs` (2D profile graph, fragments, loops,
  regions, containment, and boundary attribution)
- Modify: `crates/modeling-module/src/operation/sketch.rs` (profile computation helper),
  `crates/modeling-module/src/operation/extrude.rs` (`RegionSelection`),
  `crates/modeling-module/src/persistent_data.rs` (walk)
- Create: `crates/modeling-module/tests/regions.rs`

---

### Task 4.0: 2D profile graph

**Goal:** One deep module owns sketch-region identity. Callers ask for regions and
boundary fragments; they do not reverse-engineer identity from OCCT faces.

**Files:** create `crates/modeling-module/src/profile.rs`; test
`crates/modeling-module/tests/profile.rs`.

**Interface:**

```rust
use crate::topo::name::{CurveFragmentKey, RegionKey};
use crate::operation::sketch::{Point2D, Sketch};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub fragments: Vec<CurveFragment>,
    pub loops: Vec<ProfileLoop>,
    pub regions: Vec<ProfileRegion>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CurveFragment {
    pub key: CurveFragmentKey,
    pub source_entity: uuid::Uuid,
    pub start: ProfileVertex,
    pub end: ProfileVertex,
    pub curve: FragmentCurve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileVertex {
    pub point: Option<uuid::Uuid>, // Some when it comes from a sketch point.
    pub ordinal: u32,             // Deterministic for intersection-only vertices.
}

#[derive(Debug, Clone, PartialEq)]
pub enum FragmentCurve {
    Line { from: Point2D, to: Point2D },
    Arc { center: Point2D, radius: f64, start: f64, end: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileLoop {
    pub fragments: Vec<CurveFragmentKey>,
    pub clockwise: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileRegion {
    pub key: RegionKey,
    pub outer: ProfileLoop,
    pub holes: Vec<ProfileLoop>,
    pub probe: Point2D,
}

/// Persistent reference to one profile region, resolved on every rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionRef {
    /// Semantic profile region selected at pick time.
    pub key: RegionKey,
    /// Sketch-plane point inside the region at selection time.
    pub probe: Point2D,
    /// Bounding curve fragments at selection time (sorted), the repair fallback.
    pub boundary: Vec<CurveFragmentKey>,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum BuildProfileError {
    #[error("The sketch contains unsupported overlapping curve segments.")]
    UnsupportedOverlap,
}

/// Builds deterministic curve fragments, loops, and regions from a sketch.
///
/// Open curves are allowed; they simply do not contribute to regions.
pub fn build_profile(sketch_id: uuid::Uuid, sketch: &Sketch) -> Result<Profile, BuildProfileError>;

impl Profile {
    #[must_use]
    pub fn region_containing(&self, p: Point2D) -> Option<&ProfileRegion>;

    #[must_use]
    pub fn resolve_region(&self, reference: &RegionRef) -> Option<&ProfileRegion>;
}
```

**Implementation notes:**
- Split all line-line, line-circle/arc, and circle/arc-circle/arc intersections in 2D.
- Sort fragments deterministically by source entity id, parameter range, then endpoints.
- A circle with no intersections becomes one fragment whose `start` and `end` are the
  same virtual `ProfileVertex` (`point: None`, deterministic ordinal), anchored at
  parameter 0. Arc angles are ccw; a split arc whose sweep crosses parameter 0 stays
  one fragment (wrap with `rem_euclid(TAU)`).
- **Stability contract:** `CurveFragmentKey` ordinals are stable across geometric
  edits (moved points, changed radii) that do not add or remove intersections. A
  topology-changing edit may shift ordinals on the affected entity; downstream
  references then resolve through the probe/fingerprint fallbacks or fail as a
  `StepError` (repairable in phase 8.9). Split-vertex-based fragment identity is the
  upgrade path if that repair proves too lossy in practice.
- Build loops from directed fragments. Outer loops and holes are classified by winding
  and containment.
- Compute each region's `RegionKey` from its sorted boundary fragment keys plus an
  ordinal for true ties.
- Do not use OCCT shape identity for region identity. OCCT is used later only to turn
  the selected loops into planar faces.

**Sizing note:** this is the biggest task in the plan. Budget as much time for it as
for the rest of phase 4 combined; the edge cases live in the intersection and
tolerance handling. Split it into two commits:

1. ``feat(modeling-module): split sketch curves at intersections`` (fragments and
   `ProfileVertex` construction, with intersection tests: line-line, line-arc,
   arc-arc, tangential touch, no intersection)
2. ``feat(modeling-module): build deterministic sketch profile graph`` (loops,
   regions, containment, `RegionRef` resolution)

**Tests:**
- Single square: 4 fragments, 1 loop, 1 region.
- Square with circular hole: 5 source entities, 2 regions (ring and disk), deterministic
  outer/hole classification.
- Two overlapping circles: split into fragments and produce exactly 3 regions; every
  region has a stable `RegionKey` across two builds.
- Open polyline: fragments exist, no regions, no error.

**Verify:** `cargo nextest run -p modeling-module profile` then `cargo make verify`

**Commit:** two commits, see the sizing note above.

---

### Task 4.1: occara face building from region loops

**Goal:** `Face::from_wires(outer, holes) -> Result<Face, _>` and
`Face::contains_point(&Point) -> bool` as an adapter from one profile region's loops to
an OpenCASCADE face. Identity and region discovery stay in `profile.rs`: OCCT never
discovers regions (the profile graph already did), it only realizes one region's loops
as a face.

**Files:** the five Recipe A layers; test `crates/occara/tests/regions.rs`.

**Steps:**

- [x] **C++** (include `BRepBuilderAPI_MakeFace.hxx`, `BRepClass_FaceClassifier.hxx`):

```cpp
// Free function in occara::shape. Builds one planar face from an outer wire and
// hole wires:
//   BRepBuilderAPI_MakeFace make_face(outer.wire);
//   for each hole: make_face.Add(TopoDS::Wire(hole.wire.Reversed()));
// Check IsDone() and signal failure with the FilletBuilder_build try/catch +
// Result pattern in cxx_wrapper.hpp. The area tests below catch a wrong hole
// orientation.
Face Face_from_wires(const Wire &outer, const ShapeList &holes);

// Member on Face:
// BRepClass_FaceClassifier c(face, point.point, 1e-9);
// return c.State() == TopAbs_IN || c.State() == TopAbs_ON;
bool contains_point(const geom::Point &point) const;
```

  Hole wires arrive as a `ShapeList` (task 1.3) of wires, downcast with
  `TopoDS::Wire`. The wires themselves come from task 1.5's fallible `Wire::new` on
  the Rust side, so a disconnected loop fails there, before OCCT sees it.

- [x] **Rust**:

```rust
impl Face {
    /// Planar face from one outer loop wire and its hole wires.
    ///
    /// # Errors
    /// Returns [`FromWiresError`] when the loops do not bound a valid planar face.
    pub fn from_wires(outer: &Wire, holes: &[&Wire]) -> Result<Self, FromWiresError>;

    /// True when the point lies inside or on the boundary of the face.
    #[must_use]
    pub fn contains_point(&self, point: &geom::Point) -> bool;
}
```

- [x] **Tests** `crates/occara/tests/regions.rs` (all on the XY plane, z = 0):
  - square outer wire + circle hole wire → one face with area `1 - pi r^2`; the
    circle alone as outer → one face with area `pi r^2`.
  - lens outer loop (the two arcs of overlapping unit circles, centers 0.6 apart) →
    one face whose area matches the analytic lens area within `1e-6`.
  - single square → 1 face, area 1.
  - an open outer loop fails in `Wire::new` or `from_wires` with an `Err`, no abort.
  - `contains_point`: center of the square is inside, `(2, 2, 0)` is not.

**Acceptance criteria:**
- [x] Hole and lens cases produce the exact areas above; failures are `Err`, never a
      process abort.

**Verify:** `cargo nextest run -p occara regions` then `cargo make verify`

**Commit:** ``feat(occara): build faces from profile region loops``

---

### Task 4.2: Regions in the sketch step

**Goal:** The walk computes all regions of a sketch and exposes them deterministically
ordered.

**Files:** `crates/modeling-module/src/persistent_data.rs`,
`crates/modeling-module/src/operation/sketch.rs`;
tests `crates/modeling-module/tests/regions.rs`.

**Steps:**

- [x] Add to `operation/sketch.rs` a pure helper (used by the walk and later by the
  sketch-editing UI for shading):

```rust
/// One enclosed area of the sketch, in world coordinates on the sketch plane.
#[derive(Debug, Clone)]
pub struct SketchRegion {
    pub key: RegionKey,
    pub face: occara::shape::Face,
    /// Curve fragments bounding this region.
    pub boundary: Vec<CurveFragmentKey>, // sorted, deduped
}

/// Computes all regions by building a Profile, then converting each profile
/// region's loops to an OpenCASCADE face. A sketch with only open curves is
/// `Ok(vec![])` (an unfinished sketch is normal, not an error).
///
/// # Errors
/// Returns [`ComputeRegionsError`] on unsupported overlaps ([`BuildProfileError`])
/// and on wire or face conversion failures.
pub fn compute_regions(sketch_id: Uuid, sketch: &Sketch)
    -> Result<Vec<SketchRegion>, ComputeRegionsError>;
```

  Implementation:
  1. `build_profile(sketch_id, sketch)`; a `BuildProfileError` maps into
     `ComputeRegionsError`.
  2. For each `ProfileRegion`, convert its outer loop and holes to split OCC edges via
     a new `fragment_edge(&FragmentCurve, Plane) -> Option<Edge>` helper next to
     `entity_edge` (lines via `Edge::line`, full circles via `Edge::circle`, partial
     arcs via the three-point form computed from the angle range).
  3. Build the region's outer wire and hole wires with the fallible `Wire::new`
     (task 1.5), then `Face::from_wires` (task 4.1). Any failure maps into
     `ComputeRegionsError` naming the region.
  4. Carry `RegionKey` and `CurveFragmentKey` directly from the profile. Do not infer
     boundary identity from OCCT edges.
  5. Sort regions with the profile's deterministic order.

- [x] The walk's `apply_sketch` stores regions in `SketchOutput` (extend the struct
  from task 2.3 with `regions: Vec<SketchRegion>`), still storing the per-entity edge
  attribution for extrude side-face naming. An `Err` from `compute_regions` becomes a
  `StepError` naming the sketch step. When a sketch has open curves only, `regions`
  is empty (no error: an unfinished sketch is normal).

- [x] **Tests** `tests/regions.rs`: sketch with two overlapping circles (new data model)
  → 3 regions, each `boundary` lists the exact profile fragment keys around that region;
  square-with-hole sketch → ring boundary lists the 4 line fragments plus the circle
  fragments, disk lists the circle fragments only.

**Acceptance criteria:**
- [x] Region counts and boundary attributions are deterministic across repeated calls
      (assert by computing twice and comparing).

**Verify:** `cargo nextest run -p modeling-module regions` then `cargo make verify`

**Commit:** ``feat(modeling-module): compute sketch regions``

---

### Task 4.3: Region selection on extrude

**Goal:** `Extrude` targets a subset of regions; the walk extrudes exactly those.

**Files:** `crates/modeling-module/src/profile.rs`,
`crates/modeling-module/src/operation/extrude.rs`, `crates/modeling-module/src/persistent_data.rs`;
tests `crates/modeling-module/tests/regions.rs`.

**Steps:**

- [x] Data model:

```rust
use crate::profile::RegionRef;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegionSelection {
    /// Every region of the sketch (default, preserves current behavior).
    All,
    Regions(Vec<RegionRef>),
}

```

  `RegionRef` lives in `profile.rs` (manual `Eq`/`Hash` for the float field, as usual).
  Add `regions: RegionSelection` to `Extrude` with `Default` = `All`, plus
  `ExtrudeChange::SetRegions(RegionSelection)` and its `undo_history_name`
  ("Set regions").

- [x] Resolution in `apply_extrude`:

```rust
fn resolve_region<'a>(regions: &'a [SketchRegion], r: &RegionRef, plane: Plane)
    -> Option<&'a SketchRegion>
{
    if let Some(hit) = regions.iter().find(|reg| reg.key == r.key) {
        return Some(hit);
    }
    let probe3d = lift(plane, r.probe);
    if let Some(hit) = regions.iter().find(|reg| reg.face.contains_point(&probe3d)) {
        return Some(hit);
    }
    // Fallback: best boundary overlap (Jaccard), unique maximum required.
    ...
}
```

  Jaccard = `|intersection| / |union|` of the fragment sets; require `> 0.5` and a
  strict unique maximum, else `None`. A `None` adds
  `StepError { message: "An extrude region could not be found after rebuilding." }`
  for that ref and the ref is skipped; if all refs fail, the step is skipped.

- [x] Extrusion of multiple regions: extrude each resolved region face separately with
  `extrude_op` (naming per task 2.3, the per-entity attribution still works because
  side faces are attributed via `op.generated(edge)` per *region boundary* edge; adapt
  the attribution source: instead of `SketchOutput.edges`, attribute each region
  boundary edge with the profile fragment key from task 4.2). Fuse the per-region solids in the
  deterministic region order, remapping names through each `fuse_op` with
  `apply_operation`. Then merge into the body (Add/Subtract) exactly as in task 2.3.
  `RegionSelection::All` follows the same path with every region selected.
  Delete the old single-face path.

- [x] **Tests** (`tests/regions.rs`):

```rust
#[test] fn extrude_lens_of_two_circles_only() {
    // sketch: two overlapping circles. extrude with one RegionRef whose probe is
    // the midpoint between centers. Build: resulting solid mass() is close to
    // lens_area * depth (within 2%), much smaller than either cylinder.
}
#[test] fn extrude_ring_cuts_hole() {
    // square with circular hole; extrude only the ring region;
    // mass() == (1 - pi r^2) * depth within 2%.
}
#[test] fn region_reference_survives_resize() {
    // extrude the lens; then enlarge one circle via SetCircleRadius;
    // rebuild: no StepError, mass changed but still ~lens of the new geometry
    // (assert: no errors and mass < min cylinder volume).
}
#[test] fn dead_region_reports_error() {
    // move the circles apart so no overlap exists; rebuild;
    // exactly one StepError mentioning the extrude region.
}
#[test] fn region_reference_survives_added_intersection() {
    // extrude the ring region of the square-with-hole sketch; then add a line
    // crossing the square (splits boundary fragments, shifting ordinals on the
    // affected entities); rebuild: no StepError, the extruded region is the one
    // containing the stored probe point (probe fallback resolves it).
}
```

**Acceptance criteria:**
- [x] All four tests green: multi-area selection works and survives edits.

**Verify:** `cargo nextest run -p modeling-module` then `cargo make verify`

**Commit:** ``feat(modeling-module): extrude selected sketch regions``

---

## Phase exit criteria

- [x] A single sketch with overlapping curves exposes every enclosed area as an
      individually extrudable region.
- [x] Region references re-resolve after sketch edits and fail loudly (as `StepError`)
      when the area genuinely disappears.
