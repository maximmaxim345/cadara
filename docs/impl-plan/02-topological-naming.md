# Phase 2: Topological Naming

**Goal:** Replace index-based subshape references (`FaceRef { index }`, `EdgeRef { index }`)
with persistent `TopoName`s that survive rebuilds and upstream edits. The model walk
produces a `BuiltModel` carrying a name registry and per-step errors instead of a bare
`Shape`.

**Depends on:** phase 1 (identity, history, geometric queries).
**Consumed by:** picking (5), fillet UI (7), regions (4).

**The scheme in one paragraph:** Every feature is a topology transformer. It consumes
named topology and emits new topology whose names record *why they exist* and which
earlier named topology caused them to exist. That creates a semantic name graph: for
example, "this edge on a chamfer" can point to the chamfer step, the chamfered edge, and
the adjacent named face, and that chamfered edge may itself point back through an extrude
to a sketch-region boundary fragment. After every kernel operation the registry remaps
semantic names to live B-Rep subshapes using task 1.3's history API
(`modified`, `generated`, `is_deleted`). One semantic name may resolve to several live
fragments after a cut or split; user references carry a selector, adjacency, and a
geometric fingerprint to choose one fragment or intentionally target all fragments.

**File structure:**
- Create: `crates/modeling-module/src/topo.rs` (module decl + docs)
- Create: `crates/modeling-module/src/topo/name.rs` (`TopoName`, `NameTag`,
  `SubshapeKind`, `CurveFragmentKey`, `RegionKey`, `Fingerprint`, `TopoRef`)
- Create: `crates/modeling-module/src/topo/registry.rs` (`NameRegistry`)
- Rewrite: `crates/modeling-module/src/persistent_data.rs` (walk → `BuiltModel`)
- Modify: `crates/modeling-module/src/operation/fillet.rs` (name-based targets)
- Modify: `crates/modeling-workspace/src/viewport/scene_nodes.rs` (ModelNode outputs
  `BuiltModel`)
- Tests: `crates/modeling-module/tests/topo_naming.rs`,
  extend `crates/modeling-module/tests/walk.rs`

---

### Task 2.1: Name types

**Goal:** The vocabulary of names, serializable and orderable.

**Files:** create `topo.rs`, `topo/name.rs`; register `pub mod topo;` in
`crates/modeling-module/src/lib.rs`.

**Steps:**

- [x] Write `topo/name.rs`:

```rust
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SubshapeKind {
    Face,
    Edge,
    Vertex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CapSide {
    Start,
    End,
}

/// Stable identity of one split sketch curve fragment in a solved profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CurveFragmentKey {
    pub entity: Uuid,
    pub fragment: u32,
}

/// Stable identity of one sketch region computed by the profile module.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionKey {
    pub sketch: Uuid,
    pub boundary: Vec<CurveFragmentKey>,
    /// Disambiguates genuinely identical boundary sets after deterministic sorting.
    pub ordinal: u32,
}

/// Persistent identity of one subshape of the built model.
///
/// `step` is the feature step whose operation first created the subshape. `tag` encodes
/// why it exists within that step. `parents` are the named inputs that caused this
/// topology to exist. Names never encode B-Rep indices or coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoName {
    pub step: Uuid,
    pub kind: SubshapeKind,
    pub tag: NameTag,
    pub parents: Vec<TopoName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NameTag {
    /// Cap face of an extrude. The source region is part of the tag because
    /// a single extrude step can extrude several profile regions.
    ExtrudeCap { region: RegionKey, side: CapSide },
    /// Side face swept from one profile boundary fragment.
    ExtrudeSide { boundary: CurveFragmentKey },
    /// Edge of an extrude cap swept from one profile boundary fragment.
    ExtrudeCapEdge { boundary: CurveFragmentKey, side: CapSide },
    /// Edge swept from one profile vertex. `incident` are the two boundary
    /// fragments that meet at that vertex, sorted deterministically.
    ExtrudeSpineEdge {
        point: Uuid,
        incident: [CurveFragmentKey; 2],
    },
    /// Face created by filleting the first parent edge.
    FilletFace,
    /// Boundary edge of a fillet face against the second parent face.
    FilletBoundaryEdge { side: u8 },
    /// Face created by chamfering the first parent edge.
    ChamferFace,
    /// Boundary edge of a chamfer face against the second parent face.
    ChamferBoundaryEdge { side: u8 },
    /// Internal diagnostic only. UI-persisted picks must never use this.
    UnnamedDiagnostic { index: u32 },
}

/// Geometric snapshot used to repair references when a name no longer resolves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub centroid: [f64; 3],
    /// Area for faces, length for edges, 0.0 for vertices.
    pub size: f64,
}

/// A user-held reference: the name plus a repair fingerprint recorded at pick time.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RefSelector {
    /// Select every live subshape currently produced by this semantic name.
    All,
    /// Select one live subshape using adjacency first, then fingerprint repair.
    Single,
    /// Select one fragment by index into the deterministically sorted live list.
    Fragment { index: u32 },
}

/// A user-held reference: semantic name plus enough context to choose a live fragment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopoRef {
    pub name: TopoName,
    pub selector: RefSelector,
    pub fingerprint: Fingerprint,
    pub adjacency: Vec<TopoName>,
}
```

  `Fingerprint` and `TopoRef` contain `f64`, so hand-write `Eq` and `Hash` with
  `to_bits()` like `Point2D` in `operation/sketch.rs` does, and add `PartialOrd`/`Ord`
  via `total_cmp` on the float fields (needed because selection sets are `BTreeSet`s in
  phase 5). Implement `Ord` manually; do not derive it next to a manual `PartialOrd`
  (clippy `derive_ord_xor_partial_ord`).

  Keep `parents` small and semantic. For example, a chamfer boundary edge has the
  chamfered target edge and the adjacent named face as parents; that target edge may in
  turn have an extrude side face or sketch boundary fragment in its own parents.

- [x] Doc-comment the module (`topo.rs`) with a 10-line summary of the scheme (copy the
  paragraph at the top of this document, adjusted).

**Acceptance criteria:**
- [x] `cargo make verify` passes (types compile, docs lint clean, serde derives work).

**Verify:** `cargo make verify`

**Commit:** ``feat(modeling-module): add topological name types``

---

### Task 2.2: Name registry

**Goal:** The bookkeeping structure that maps names to live subshapes during a walk and
remaps them through operations.

**Files:** create `topo/registry.rs`; test `crates/modeling-module/tests/topo_naming.rs`.

**Steps:**

- [x] Write `topo/registry.rs`:

```rust
use super::name::{Fingerprint, NameTag, SubshapeKind, TopoName, TopoRef};
use occara::shape::{Shape, ShapeOperation};
use uuid::Uuid;

/// Maps semantic [`TopoName`]s to live subshapes of the model being built.
///
/// Backed by a plain vector, model sizes stay small at this stage.
// ponytail: linear scans, switch to an id-keyed map if walks get slow
#[derive(Debug, Clone, Default)]
pub struct NameRegistry {
    entries: Vec<(TopoName, Vec<LiveSubshape>)>,
}

#[derive(Debug, Clone)]
pub struct LiveSubshape {
    pub shape: Shape,
    pub fingerprint: Fingerprint,
}

impl NameRegistry {
    #[must_use]
    pub fn resolve(&self, name: &TopoName) -> &[LiveSubshape] {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map_or(&[], |(_, live)| live.as_slice())
    }

    #[must_use]
    pub fn name_of(&self, sub: &Shape) -> Option<&TopoName> {
        self.entries
            .iter()
            .find(|(_, live)| live.iter().any(|s| s.shape.is_same(sub)))
            .map(|(n, _)| n)
    }

    /// Registers a subshape created by the current step. Ignores duplicates under
    /// the same semantic name so callers can over-report safely.
    pub fn insert(&mut self, name: TopoName, sub: Shape) {
        let live = LiveSubshape { fingerprint: Self::fingerprint(&sub), shape: sub };
        if let Some((_, existing)) = self.entries.iter_mut().find(|(n, _)| *n == name) {
            if existing.iter().all(|s| !s.shape.is_same(&live.shape)) {
                existing.push(live);
            }
        } else {
            self.entries.push((name, vec![live]));
        }
    }

    #[must_use]
    pub fn fingerprint(sub: &Shape) -> Fingerprint { /* see below */ }

    /// Remaps every tracked name through one kernel operation and names
    /// whatever new topology the history attributes to tracked subshapes.
    /// Unattributed new subshapes get diagnostic-only names owned by `step`.
    pub fn apply_operation(&mut self, op: &ShapeOperation, step: Uuid, result: &Shape) {
        let mut next: Vec<(TopoName, Vec<LiveSubshape>)> = Vec::new();

        for (name, live_shapes) in std::mem::take(&mut self.entries) {
            let mut remapped = Vec::new();
            for live in live_shapes {
                let sub = live.shape;
                if op.is_deleted(&sub) {
                    continue;
                }
                let modified = op.modified(&sub);
                match modified.len() {
                    0 => {
                        // Untouched: keep it if it still exists in the result.
                        if contains_same(result, &sub) {
                            remapped.push(LiveSubshape {
                                fingerprint: Self::fingerprint(&sub),
                                shape: sub,
                            });
                        }
                    }
                    1 => {
                        let shape = modified.into_iter().next().expect("len is 1");
                        remapped.push(LiveSubshape {
                            fingerprint: Self::fingerprint(&shape),
                            shape,
                        });
                    }
                    _ => {
                        // A split: the semantic name now resolves to several live
                        // fragments. Keep them all under the original name, in
                        // deterministic order (RefSelector::Fragment indexes into it).
                        for frag in sorted_deterministic(modified) {
                            remapped.push(LiveSubshape {
                                fingerprint: Self::fingerprint(&frag),
                                shape: frag,
                            });
                        }
                    }
                }
            }
            if !remapped.is_empty() {
                next.push((name, remapped));
            }
            // Generated topology (for example fillet faces) is claimed by the
            // caller via `generated`, not here, because the correct tag depends
            // on the operation. See WalkState::apply_fillet.
        }

        self.entries = next;
        self.name_unclaimed_diagnostics(step, result);
    }

    /// Assigns diagnostic-only names to result subshapes no semantic entry points at.
    /// Deterministic: candidates sorted by centroid before indexing.
    pub fn name_unclaimed_diagnostics(&mut self, step: Uuid, result: &Shape) { /* see below */ }
}
```

  Helpers (same file, private):

```rust
fn contains_same(shape: &Shape, sub: &Shape) -> bool {
    subshapes_of_kind(shape, kind_of(sub)).any(|s| s.is_same(sub))
}

/// Total order on shapes by centroid then size, `f64::total_cmp` per component.
/// Used everywhere a set of subshapes needs a reproducible order.
fn sorted_deterministic(shapes: Vec<Shape>) -> Vec<Shape> { ... }
```

  `fingerprint`: match on `shape_type()`, use `Face::centroid`/`area`,
  `Edge::centroid`/`length`, `Vertex::point` with size `0.0`.

  `name_unclaimed_diagnostics`: for each kind in `[Face, Edge, Vertex]`, collect result
  subshapes of that kind where `self.name_of(sub).is_none()`, sort with
  `sorted_deterministic`, insert with `NameTag::UnnamedDiagnostic { index }` counting per
  kind from the current number of diagnostic entries for `step`. Diagnostic names are
  not valid persistent UI picks.

  `kind_of`/`subshapes_of_kind`: small private helpers over `shape_type()` and the three
  iterators, mapping through `Shape::from_face` etc.

- [x] **Resolution with fallback** (public, used by features):

```rust
/// Resolves a user reference: exact semantic name first, then selector/adjacency,
/// then nearest fingerprint repair of the same kind.
#[must_use]
pub fn resolve_ref(&self, r: &TopoRef, tolerance: f64) -> Vec<&Shape>;
```

  Resolution order:
  1. Resolve `r.name`. If the selector is `All`, return every live shape.
  2. If selector is `Fragment { index }`, sort the live shapes with
     `sorted_deterministic` and return the one at `index` if present.
  3. If selector is `Single`, score the live shapes by adjacency first: a candidate that
     shares more resolved adjacent names wins.
  4. Break remaining ties by fingerprint: pick the candidate minimizing centroid
     distance, accept only if distance `< tolerance` and
     `(size - r.fingerprint.size).abs() <= 0.1 * r.fingerprint.size.max(1e-9)`.
  5. Return an empty vector on ambiguity or no acceptable candidate. Walk code turns that
     into a `StepError`; it never silently picks an arbitrary candidate.

- [x] **Tests** in `tests/topo_naming.rs` (pure registry, no walk yet):

```rust
// build face + extrude via occara directly, then:
#[test] fn registry_survives_a_boolean() {
    // register extrude side faces with ExtrudeSide { boundary } tags (call the
    // future naming helper inline here: op.generated(edge) per input edge),
    // fuse with a second overlapping box via fuse_op,
    // apply_operation, assert every original name still resolves (possibly to
    // several live fragments) and no entry points at a stale shape:
    // for each entry, contains_same(result, shape) holds.
}
#[test] fn ui_pickables_are_never_diagnostic_names() {
    // Build square -> extrude -> subtract -> fillet. Enumerate every face/edge that
    // rich_mesh would expose to the UI. Assert every pickable has a semantic name and
    // no name contains NameTag::UnnamedDiagnostic.
}
#[test] fn unclaimed_naming_is_deterministic() {
    // run the same fuse twice from scratch, assert the diagnostic name -> centroid
    // mapping is identical across runs.
}
#[test] fn fingerprint_fallback_recovers_lost_name() {
    // resolve_ref with a name whose step uuid was replaced (simulating a
    // recreated upstream step) but a fingerprint matching an existing face.
}
```

**Acceptance criteria:**
- [x] The four tests pass.
- [x] `NameRegistry` is `Send + Sync` (compile-time assert in the test file:
      `fn assert_send_sync<T: Send + Sync>() {}` called with the type).

**Verify:** `cargo nextest run -p modeling-module topo_naming` then `cargo make verify`

**Commit:** ``feat(modeling-module): add topological name registry``

---

### Task 2.3: Walk rework, `BuiltModel`, step errors

**Goal:** `PersistentData::shape()` becomes `PersistentData::build()` returning shape +
registry + errors; extrude and sketch steps register names; booleans remap them; failures
stop being silent.

**Files:** rewrite parts of `crates/modeling-module/src/persistent_data.rs`; adjust
`crates/modeling-workspace/src/viewport/scene_nodes.rs` and
`crates/cadara/src/lib.rs` only as far as compilation requires; extend
`crates/modeling-module/tests/walk.rs`.

**Steps:**

- [x] Define in `persistent_data.rs`:

```rust
/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
}

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub step: Uuid,
    pub message: String,
}

impl PersistentData {
    #[must_use]
    pub fn build(&self) -> BuiltModel { /* the walk */ }

    /// Convenience for callers that only need geometry.
    #[must_use]
    pub fn shape(&self) -> Shape { self.build().shape }
}
```

  Keep `PartialEq` off `BuiltModel` and let the model node stay uncached
  (`#[node(ModelNode -> !)]`, which it already is). The tracked project view already
  limits recomputation to actual data changes.

- [x] **Sketch step naming** (in `WalkState::apply_sketch`): do not register sketch
  output in the registry at all (sketch faces are consumed by extrude, never referenced
  directly). Keep the existing `sketch_outputs: HashMap<Uuid, (Face, Plane)>` map but
  extend the stored value with the per-fragment edges so extrude can attribute side
  faces:

```rust
struct SketchOutput {
    face: Face,
    plane: Plane,
    /// Minimal single-loop profile key used until phase 4 adds the full profile graph.
    region: RegionKey,
    /// One entry per boundary edge: (owning profile fragment, the edge).
    boundary_edges: Vec<(CurveFragmentKey, Edge)>,
}
```

  Build `edges` while constructing the wire: you create each `Edge` from a primitive, so
  record `(primitive_id, occurrence_counter_for_that_id, edge)` before adding it to the
  wire. After `wire.face()`, re-match: for each edge of `face` (via `face.edges()`),
  find the built edge whose `centroid()` is within `1e-9` and take its attribution
  (OCCT may re-orient but not move edges when making the face). If no match is found,
  attribute as `(Uuid::nil(), index, edge)` and continue.

  This phase uses a minimal single-loop profile adapter: each sketch primitive becomes
  one `CurveFragmentKey { entity: primitive_id, fragment: 0 }`, and a closed sketch gets
  one `RegionKey { sketch: step_id, boundary, ordinal: 0 }`. Phase 4 replaces this with
  the full profile graph that splits intersections and computes multiple regions.

- [x] **Extrude step naming** (in `WalkState::apply_extrude`): switch to
  `face.extrude_op(&vector)` from task 1.3. On success:

```rust
let op = sketch.face.extrude_op(&scaled_vector(&normal, depth));
let Ok(solid) = op.shape() else {
    self.errors.push(StepError { step, message: "Extrude failed in the kernel.".into() });
    return;
};
let mut names = NameRegistry::default();
let region = sketch.primary_region_key(); // phase 4 replaces this with selected regions
if let Some(cap) = op.first_shape() {
    names.insert(TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap { region: region.clone(), side: CapSide::Start },
        parents: vec![],
    }, cap);
}
if let Some(cap) = op.last_shape() {
    names.insert(TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap { region: region.clone(), side: CapSide::End },
        parents: vec![],
    }, cap);
}
for (boundary, edge) in &sketch.boundary_edges {
    for face in op.generated(&Shape::from_edge(edge)) {
        names.insert(TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeSide { boundary: *boundary },
            parents: vec![],
        }, face);
    }
    // cap edges: the input edge itself maps to the start cap edge (modified/or same),
    // its translated copy to the end cap edge:
    // start edge: op.modified(edge) or, when empty, the edge itself if still in result
    // end edge:   generated shapes of kind Edge from the edge's vertices give side
    //             edges; the end cap edge is found as the face-boundary matching
    //             translation. Where history leaves a cap edge unattributed, derive
    //             it by adjacency: the edge shared by the named cap face and the
    //             named side face of `boundary` gets ExtrudeCapEdge { boundary, side }.
    //             Cap edges must not fall back to diagnostic names (global rule:
    //             everything pickable is semantically named).
}
// side edges from sketch vertices:
for each vertex of sketch.face (via face edges' endpoints, dedup by is_same) {
    for edge in op.generated(&Shape::from_vertex(&v)) {
        // point: stable sketch point id from the profile vertex.
        // incident: the two boundary fragments touching the profile vertex.
        names.insert(TopoName {
            step,
            kind: SubshapeKind::Edge,
            tag: NameTag::ExtrudeSpineEdge { point, incident },
            parents: vec![],
        }, edge);
    }
}
names.name_unclaimed_diagnostics(step, &solid);
```

  Symmetric extrude builds two prisms and fuses: name both prisms as above with distinct
  `CapSide`/direction tags (add a `side_index` field to the tag if needed). It is not
  acceptable for UI-pickable symmetric-extrude topology to fall back to diagnostic names.

  Then merge into the body: `Add` mode with existing body uses `fuse_op`, `Subtract`
  uses `subtract_op`. Merge the freshly-built `names` into `self.names`
  (`self.names.entries.extend(...)` via a `pub(crate) fn merge(&mut self, other: Self)`)
  **before** calling `self.names.apply_operation(&bool_op, step, &new_body)`, so both
  the old body's names and the new prism's names get remapped through the boolean.

- [x] **Fillet step naming** (in `WalkState::apply_fillet`, together with task 2.4's
  target change): after a successful `builder.build()`:
  - remap: `self.names.apply_operation_fillet(...)`. `FilletBuilder` is not a
    `ShapeOperation`; add a small adapter: give `NameRegistry` a second method
    `apply_history(&mut self, history: &impl ShapeHistory, step, result)` and define

```rust
/// History accessors shared by ShapeOperation and FilletBuilder.
pub trait ShapeHistory {
    fn modified(&self, sub: &Shape) -> Vec<Shape>;
    fn generated(&self, sub: &Shape) -> Vec<Shape>;
    fn is_deleted(&self, sub: &Shape) -> bool;
}
```

  in `crates/occara/src/shape.rs`, implemented by both types, and make
  `apply_operation` a thin wrapper over `apply_history`.
  - before remapping, claim fillet faces: for each filleted edge `e` with semantic name
    `n`, `builder.generated(&Shape::from_edge(&e))` → insert `NameTag::FilletFace`
    faces with `parents: vec![n.clone()]`.
  - claim fillet boundary edges by pairing generated/modified edges with the adjacent
    named faces they bound. Use `NameTag::FilletBoundaryEdge { side }` and parents
    `[target_edge_name, adjacent_face_name]`.
  - insert generated fillet topology **after** `apply_history` runs (it is new topology,
    not remapped), then `name_unclaimed_diagnostics(step, &result)` last.

- [x] **Silent failures become `StepError`s** throughout the walk: missing sketch id on
  extrude, subtract from empty body, fillet with no resolvable edges, an extrude depth
  of zero (guard `depth.abs() <= 1e-12` before calling the kernel: the prism
  constructor throws on a zero vector and WASM cannot catch it), kernel failure.
  Exact messages (full sentences), for example
  `"Extrude references a sketch step that does not exist."`.

- [x] Fix compilation fallout: `scene_nodes.rs` `ModelNode` keeps returning
  `occara::shape::Shape` for now by calling `.build().shape` (phase 5 changes this),
  `cadara/src/lib.rs` needs no change (it only issues transactions).

- [x] **Tests** (extend `tests/walk.rs`): square → extrude produces named caps
  (`resolve` on `ExtrudeCap { side: Start/End }` returns faces with centroid z 0 and depth);
  each of the 4 side faces resolvable via `ExtrudeSide { boundary }` with the profile
  boundary fragment used to create the square's lines; a second extrude in `Subtract`
  mode keeps the first step's end cap resolvable (possibly as several live fragments);
  a walk with an extrude pointing
  at a missing sketch yields one `StepError` and an empty body rather than a panic.

**Acceptance criteria:**
- [x] Walk tests pass, including error surfacing.
- [x] The demo app still runs (`cargo run -p cadara`).

**Verify:** `cargo nextest run -p modeling-module` then `cargo make verify`

**Commit:** ``feat(modeling-module): build named topology during the model walk``

---

### Task 2.4: Name-based fillet targets

**Goal:** `FilletTarget` stores `TopoRef`s instead of indices.

**Files:** `crates/modeling-module/src/operation/fillet.rs`,
`crates/modeling-module/src/persistent_data.rs`,
`crates/cadara/src/lib.rs` (demo still uses `WholeBody`, unchanged),
tests `crates/modeling-module/tests/topo_naming.rs`.

**Steps:**

- [x] Replace in `fillet.rs` (delete `FaceRef`/`EdgeRef`):

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilletTarget {
    WholeBody,
    /// All edges of the referenced face.
    Face(TopoRef),
    Edges(Vec<TopoRef>),
}
```

  (`TopoRef` got `Eq`/`Hash`/`Ord` in task 2.1.)

- [x] Resolution in `apply_fillet`: `self.names.resolve_ref(r, 0.1)` per target, with
  kind rules: an `Edges` ref must resolve to `SubshapeKind::Edge` shapes only, and a
  `Face` ref to a single `SubshapeKind::Face`, which is then expanded to its boundary
  edges (`face.edges()`). Resolved shapes of any other kind count as unresolved. A
  target that resolves to nothing (or to the wrong kind) adds a `StepError`
  (`"A fillet reference could not be resolved after rebuilding."`) and is skipped; if
  no target yields at least one live edge, the whole step is skipped with that error.

- [x] **The acceptance test of this whole phase** (in `tests/topo_naming.rs`):

```rust
#[test]
fn fillet_reference_survives_sketch_edit() {
    // 1. Square sketch (4 lines with known uuids) + extrude(depth 1) + fillet
    //    targeting Edges([TopoRef of the ExtrudeSpineEdge between line0 and line1])
    //    with fingerprint taken from a first build.
    // 2. Build. Assert exactly the expected vertical edge got rounded:
    //    result has more faces than the unfilleted body and
    //    names.resolve on the FilletFace name returns a face.
    // 3. Edit the sketch: move the corner shared by line0/line1 outward
    //    (EditPrimitive SetTo / SetFrom), making the box asymmetric.
    // 4. Rebuild. Assert the fillet still applied (same FilletFace name
    //    resolves) and it is at the moved corner: the fillet face centroid is
    //    within 0.5 of the new corner column, not the old one.
}

#[test]
fn fillet_reports_error_when_reference_dies() {
    // Same setup, then delete line0 and line1's replacement edge entirely
    // (delete the two primitives, close the square differently).
    // Rebuild: BuiltModel.errors contains the unresolved-reference error and
    // the body is still the un-filleted box (walk continued).
}
```

**Acceptance criteria:**
- [x] Both tests pass. The first one is the definition of "topological naming works".

**Verify:** `cargo nextest run -p modeling-module` then `cargo make verify`

**Commit:** ``feat(modeling-module): reference fillet targets by topological name``

---

## Phase exit criteria

- [x] `fillet_reference_survives_sketch_edit` green.
- [x] No index-based subshape references remain
      (`grep -rn "index: usize" crates/modeling-module/src/operation/` is empty).
- [x] No UI-pickable face or edge uses `NameTag::UnnamedDiagnostic`.
- [x] Walk never panics on malformed step lists (errors surface in `BuiltModel.errors`).
