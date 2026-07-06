# Phase 1: occara Topology Foundations

**Goal:** Give Rust code everything it needs to identify, inspect, and track subshapes:
identity comparison, a vertex iterator, geometric queries (centroid/area/length), the
OpenCASCADE shape-history API (`Modified`/`Generated`/`IsDeleted`), and a mesh that knows
which triangles belong to which face and which polylines to which edge.

**Depends on:** nothing. **Consumed by:** every later phase.

All tasks follow [Recipe A](README.md#recipe-a-adding-an-occara-wrapper-used-by-phases-1-4-7).
Files touched throughout: `crates/occara/include/shape.hpp`, `crates/occara/cpp/shape.cpp`,
`crates/occara/include/cxx_wrapper.hpp`, `crates/occara/src/ffi.rs`,
`crates/occara/src/shape.rs`, plus tests in `crates/occara/tests/`.

If linking fails with an undefined OCCT symbol, add the missing toolkit to the library
list in `crates/opencascade-sys/src/lib.rs` (search for `"TKBO"` to find it).

---

### Task 1.1: Subshape identity and vertex iterator

**Goal:** `Shape::is_same`, `Shape::is_partner`, and `Shape::vertices()` exist, plus
`Shape::from_*` upcasts so faces/edges/vertices can be treated uniformly.

**Files:**
- Modify: all five Recipe A layers
- Test: `crates/occara/tests/topology.rs` (new)

**Steps:**

- [x] **C++**: add to `struct Shape` in `shape.hpp` and implement in `shape.cpp`:

```cpp
bool is_same(const Shape &other) const;    // shape.IsSame(other.shape)
bool is_partner(const Shape &other) const; // shape.IsPartner(other.shape)
```

  Add a `VertexIterator` struct mirroring the existing `EdgeIterator`
  (`TopExp_Explorer explorer{shape, TopAbs_VERTEX};` with `more()`/`next()`/`clone()`).
  Note: `TopExp_Explorer` visits shared subshapes multiple times (a box edge borders two
  faces). Deduplicate inside the iterator with a `TopTools_MapOfShape` seen-set, and add
  the same dedup to the existing `EdgeIterator` and `FaceIterator` if they lack it
  (check first: if `EdgeIterator_create` already dedups, leave it). Dedup changes what
  existing code sees, so run the full test suite after.

- [x] **C++ upcasts** (needed so history and registries can hold any subshape as `Shape`):

```cpp
static Shape from_face(const Face &face);       // Shape{face.face}
static Shape from_edge(const Edge &edge);       // Shape{edge.edge}
static Shape from_vertex(const Vertex &vertex); // Shape{vertex.vertex}
// and downcasts that must only be called after checking shape_type():
Face as_face() const;     // Face{TopoDS::Face(shape)}
Edge as_edge() const;     // Edge{TopoDS::Edge(shape)}
Vertex as_vertex() const; // Vertex{TopoDS::Vertex(shape)}
```

- [x] **Rust API** in `shape.rs`:

```rust
impl Shape {
    #[must_use] pub fn is_same(&self, other: &Self) -> bool;
    #[must_use] pub fn is_partner(&self, other: &Self) -> bool;
    #[must_use] pub fn vertices(&self) -> VertexIterator;
    #[must_use] pub fn from_face(face: &Face) -> Self;
    #[must_use] pub fn from_edge(edge: &Edge) -> Self;
    #[must_use] pub fn from_vertex(vertex: &Vertex) -> Self;
    /// Returns `None` if `shape_type()` is not `ShapeType::Face`.
    #[must_use] pub fn as_face(&self) -> Option<Face>;
    #[must_use] pub fn as_edge(&self) -> Option<Edge>;
    #[must_use] pub fn as_vertex(&self) -> Option<Vertex>;
}
```

  Guard the downcasts in Rust by checking `shape_type()` first so the C++ side never
  sees a mismatched cast.

- [x] **Test** `crates/occara/tests/topology.rs`:

```rust
use occara::shape::{Shape, ShapeType};

fn unit_box() -> Shape {
    // Build a 1x1x1 box: square face on XY extruded by (0,0,1).
    // Reuse the pattern from crates/modeling-module/src/persistent_data.rs:
    // four Edge::line calls, Wire::new, wire.face(), face.extrude(&Vector::new(0.0,0.0,1.0)).
}

#[test]
fn box_has_expected_subshape_counts() {
    let b = unit_box();
    assert_eq!(b.faces().count(), 6);
    assert_eq!(b.edges().count(), 12);
    assert_eq!(b.vertices().count(), 8);
}

#[test]
fn is_same_distinguishes_subshapes() {
    let b = unit_box();
    let faces: Vec<_> = b.faces().collect();
    let f0 = Shape::from_face(&faces[0]);
    let f0_again = Shape::from_face(&b.faces().next().unwrap());
    let f1 = Shape::from_face(&faces[1]);
    assert!(f0.is_same(&f0_again));
    assert!(!f0.is_same(&f1));
    assert_eq!(f0.shape_type(), ShapeType::Face);
    assert!(f0.as_face().is_some());
    assert!(f0.as_edge().is_none());
}
```

**Acceptance criteria:**
- [x] Counts test passes (proves dedup works).
- [x] `is_same` is true for the same subshape reached twice, false for different ones.

**Verify:** `cargo nextest run -p occara topology` then `cargo make verify`

**Commit:** ``feat(occara): add subshape identity checks and vertex iterator``

---

### Task 1.2: Geometric queries

**Goal:** Centroid and size measures for faces/edges, endpoints for edges. Needed by
topological-naming fingerprints (phase 2), deterministic ordering, and picking.

**Files:** all five Recipe A layers, extend `crates/occara/tests/topology.rs`.

**Steps:**

- [x] **C++** (include `BRepGProp.hxx`, `GProp_GProps.hxx`, `TopExp.hxx`):

```cpp
// On Face:
geom::Point centroid() const; // GProp_GProps p; BRepGProp::SurfaceProperties(face, p); p.CentreOfMass()
Standard_Real area() const;   // same, p.Mass()
// On Edge:
geom::Point centroid() const;  // BRepGProp::LinearProperties
Standard_Real length() const;
void endpoints(Vertex &first, Vertex &last) const; // TopExp::Vertices(edge, v1, v2)
```

- [x] **Rust**:

```rust
impl Face {
    #[must_use] pub fn centroid(&self) -> geom::Point;
    #[must_use] pub fn area(&self) -> f64;
}
impl Edge {
    #[must_use] pub fn centroid(&self) -> geom::Point;
    #[must_use] pub fn length(&self) -> f64;
    #[must_use] pub fn endpoints(&self) -> (Vertex, Vertex);
}
```

- [x] **Tests** (on `unit_box()`): total face area `6.0` within `1e-9`; each edge length
  `1.0`; the centroid of every face lies on the box surface (one coordinate is exactly
  `0.0` or `1.0`, the others `0.5`); `endpoints` of any edge are `1.0` apart.

**Acceptance criteria:**
- [x] All measures match the analytic values for the unit box within `1e-9`.

**Verify:** `cargo nextest run -p occara topology` then `cargo make verify`

**Commit:** ``feat(occara): add centroid, area, length and endpoint queries``

---

### Task 1.3: Shape operation history

**Goal:** A `ShapeOperation` type wrapping any `BRepBuilderAPI_MakeShape` so callers can
ask, per input subshape, what it became. This is the kernel-level basis of topological
naming.

**Files:** all five Recipe A layers, new test `crates/occara/tests/history.rs`.

**Steps:**

- [x] **C++** in `shape.hpp`/`shape.cpp` (include `BRepAlgoAPI_Fuse.hxx`,
  `BRepAlgoAPI_Cut.hxx`, `BRepAlgoAPI_Common.hxx`, `BRepPrimAPI_MakePrism.hxx`):

```cpp
struct ShapeList {
  TopTools_ListOfShape shapes;
  size_t size() const;
  Shape at(size_t index) const; // iterate the list to index, wrap in Shape
};

struct ShapeOperation {
  std::unique_ptr<BRepBuilderAPI_MakeShape> maker;

  Shape shape() const;                       // maker->Shape()
  bool is_done() const;                      // maker->IsDone()
  ShapeList modified(const Shape &sub) const;  // maker->Modified(sub.shape)
  ShapeList generated(const Shape &sub) const; // maker->Generated(sub.shape)
  bool is_deleted(const Shape &sub) const;     // maker->IsDeleted(sub.shape)
  // Prism-only extras, null Shape when the maker is not a prism
  // (dynamic_cast<BRepPrimAPI_MakePrism*>(maker.get())):
  Shape first_shape() const; // bottom cap of an extrusion
  Shape last_shape() const;  // top cap
};
```

  Constructor functions (each heap-allocates the maker and calls `Build()`). Wrap the
  maker construction and `Build()` call in try/catch at the FFI wrapper (the
  `FilletBuilder_build` pattern in `cxx_wrapper.hpp`); a caught `Standard_Failure`
  stores a failed operation so `is_done()` returns false and `shape()` errors instead
  of the process aborting. WASM cannot unwind, so the catch is a native-side backstop
  only: callers must guard degenerate inputs before calling (the walk does, task 2.3).

```cpp
ShapeOperation Shape_fuse_op(const Shape &a, const Shape &b);      // BRepAlgoAPI_Fuse
ShapeOperation Shape_subtract_op(const Shape &a, const Shape &b);  // BRepAlgoAPI_Cut
ShapeOperation Shape_intersect_op(const Shape &a, const Shape &b); // BRepAlgoAPI_Common
ShapeOperation Face_extrude_op(const Face &f, const geom::Vector &v); // BRepPrimAPI_MakePrism
```

  Note `Modified`/`Generated` on a subshape not involved in the operation returns an
  empty list, that is fine and expected.

- [x] **FilletBuilder history**: `FilletBuilder` already owns a
  `BRepFilletAPI_MakeFillet` (a `MakeShape` subclass). Add the same three accessors
  (`modified`, `generated`, `is_deleted`) directly to it. They are only valid after
  `build()` succeeded; document that. Also add `FilletBuilder::edge_count()` returning
  `make_fillet.NbEdges()` so callers can detect "nothing was added".

- [x] **Rust** in `shape.rs`:

```rust
pub struct ShapeList(pub(crate) cxx::UniquePtr<ffi::ShapeList>);
impl ShapeList {
    #[must_use] pub fn len(&self) -> usize;
    #[must_use] pub fn is_empty(&self) -> bool;
    #[must_use] pub fn get(&self, index: usize) -> Option<Shape>;
    #[must_use] pub fn to_vec(&self) -> Vec<Shape>;
}

pub struct ShapeOperation(pub(crate) cxx::UniquePtr<ffi::ShapeOperation>);

/// Error returned when a modeling operation fails to produce a result.
#[derive(Debug, thiserror::Error)]
#[error("The kernel operation did not produce a valid result.")]
pub struct OperationError;

impl ShapeOperation {
    /// # Errors
    /// Returns [`OperationError`] when the underlying algorithm reports failure.
    pub fn shape(&self) -> Result<Shape, OperationError>; // checks is_done first
    #[must_use] pub fn modified(&self, sub: &Shape) -> Vec<Shape>;
    #[must_use] pub fn generated(&self, sub: &Shape) -> Vec<Shape>;
    #[must_use] pub fn is_deleted(&self, sub: &Shape) -> bool;
    #[must_use] pub fn first_shape(&self) -> Option<Shape>; // None when is_null
    #[must_use] pub fn last_shape(&self) -> Option<Shape>;
}

impl Shape {
    #[must_use] pub fn fuse_op(&self, other: &Self) -> ShapeOperation;
    #[must_use] pub fn subtract_op(&self, other: &Self) -> ShapeOperation;
    #[must_use] pub fn intersect_op(&self, other: &Self) -> ShapeOperation;
}
impl Face {
    #[must_use] pub fn extrude_op(&self, vec: &geom::Vector) -> ShapeOperation;
}
```

  Keep the existing plain `fuse`/`subtract`/`intersect`/`extrude` methods and reimplement
  them as `self.fuse_op(other).shape().expect("boolean on valid inputs")` only if their
  current FFI functions become redundant; otherwise leave them untouched (smallest diff).

- [x] **Tests** `crates/occara/tests/history.rs`:

```rust
#[test]
fn extrude_history_names_caps_and_sides() {
    // square face on XY, extrude_op by (0,0,1)
    // - op.shape().unwrap() has 6 faces
    // - op.first_shape() and op.last_shape() are Some, both faces,
    //   first has centroid z == 0.0, last z == 1.0 (use Face::centroid from task 1.2)
    // - for each of the 4 boundary edges of the input face:
    //   op.generated(&Shape::from_edge(&edge)) contains exactly 1 face
    // - for each of the 4 vertices of the input face:
    //   op.generated(...) contains exactly 1 edge (the vertical side edge)
}

#[test]
fn fuse_history_reports_modified_faces() {
    // two overlapping boxes: unit box and the same box translated by (0.5, 0, 0)
    // (add a helper that builds a box at an offset).
    // fuse_op them. For the +X cap face of box A (find it via centroid == (1.0,0.5,0.5)):
    // it is split by the boolean, so modified(face) has len >= 1
    // and every returned shape is a Face present in the result
    // (some explorer face of result .is_same() with it).
}

#[test]
fn cut_reports_deleted_subshapes() {
    // subtract a box that fully covers half of A: faces swallowed by the cut
    // report is_deleted == true or map to modified shapes; assert at least one
    // input face of A is_deleted.
}
```

  Write these tests first against the signatures, then implement until green. Print
  actual counts with `--nocapture` if OCCT reports different (but deterministic) history
  than expected, then pin the observed deterministic values in the asserts with a comment
  naming the OCCT version assumption.

**Acceptance criteria:**
- [x] Extrude history exposes caps via `first_shape`/`last_shape` and exactly one side
      face per input edge.
- [x] Boolean history reports modified faces that `is_same`-match faces in the result.
- [x] `ShapeOperation` and `ShapeList` are `Send + Sync` (add to
      `crates/occara/tests/thread_safety.rs` following the existing pattern there).

**Verify:** `cargo nextest run -p occara history` then `cargo make verify`

**Commit:** ``feat(occara): expose shape operation history``

---

### Task 1.4: Mapped meshing

**Goal:** `Shape::mesh_mapped()` returning triangles grouped by owning face and edge
polylines grouped by owning edge, with face/edge order **identical to the iterator
order** of `faces()`/`edges()` so callers can zip them.

**Files:** all five Recipe A layers, extend `crates/occara/tests/topology.rs`.

**Steps:**

- [ ] **C++**: new struct returned by value behind `unique_ptr`:

```cpp
struct MappedMesh {
  std::vector<geom::Point> vertices;
  std::vector<size_t> indices;        // triangle list into vertices
  std::vector<size_t> face_starts;    // per face: first index into `indices`
  std::vector<size_t> face_counts;    // per face: number of indices (multiple of 3)
  std::vector<geom::Point> edge_points;  // concatenated polyline points
  std::vector<size_t> edge_starts;    // per edge: first index into edge_points
  std::vector<size_t> edge_counts;    // per edge: number of points
  // plain accessors for cxx: sizes and element getters, mirror struct Mesh
};
MappedMesh Shape_mesh_mapped(const Shape &s, double deflection);
```

  Implementation outline (start from the existing `Shape::mesh()` in `shape.cpp`):
  1. Run `BRepMesh_IncrementalMesh` with the same parameters as `mesh()` but take
     `deflection` from the argument.
  2. Iterate faces with the **same dedup logic as `FaceIterator`** (this is the ordering
     invariant; simplest way to guarantee it: reuse the iterator struct internally).
     For each face, `BRep_Tool::Triangulation(face, loc)`, append transformed nodes to
     `vertices`, append triangle indices (offset by the base vertex index, flip winding
     when `face.Orientation() == TopAbs_REVERSED`), record `face_starts`/`face_counts`.
  3. Iterate edges the same way. For each edge try
     `BRep_Tool::PolygonOnTriangulation(edge, tri, loc)` against the triangulation of
     one adjacent face (build the edge→face map with
     `TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, map)`), falling back
     to sampling the curve with `BRepAdaptor_Curve` + `GCPnts_TangentialDeflection`
     (angular deflection 0.35, curvature deflection = `deflection`). Record polyline
     points and spans. An edge with no curve (degenerate) gets an empty span.
  4. Never throw. A face with a null triangulation contributes an empty span.

- [ ] **Rust** in `shape.rs`:

```rust
pub struct MappedMesh(pub(crate) cxx::UniquePtr<ffi::MappedMesh>);

/// Triangle span of one face inside a [`MappedMesh`], in `faces()` iterator order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceSpan { pub start: usize, pub count: usize }

impl MappedMesh {
    #[must_use] pub fn vertices(&self) -> Vec<geom::Point>;
    #[must_use] pub fn indices(&self) -> Vec<usize>;
    #[must_use] pub fn face_spans(&self) -> Vec<FaceSpan>;
    /// Polylines in `edges()` iterator order.
    #[must_use] pub fn edge_polylines(&self) -> Vec<Vec<geom::Point>>;
}

impl Shape {
    /// Mesh with per-face and per-edge mapping. Spans are index-aligned with
    /// [`Shape::faces`] and [`Shape::edges`].
    #[must_use] pub fn mesh_mapped(&self, deflection: f64) -> MappedMesh;
}
```

- [ ] **Tests** (in `topology.rs`):
  - `mesh_mapped(0.01)` on `unit_box()`: `face_spans().len() == b.faces().count()`,
    `edge_polylines().len() == b.edges().count()` (the ordering invariant).
  - Every face span is non-empty and `count % 3 == 0`; the union of spans covers
    `indices` exactly (sum of counts == indices len, starts are cumulative).
  - Every triangle of face span `k` lies on face `k`: for the box this is checkable
    cheaply, all three vertices of each triangle in span `k` share the constant
    coordinate of face `k`'s centroid (within `1e-6`).
  - Each edge polyline of the box has >= 2 points and its endpoints match the edge's
    `endpoints()` within `1e-6` (in either order).

**Acceptance criteria:**
- [ ] Ordering invariant test passes.
- [ ] Box triangles verifiably lie on their mapped faces.

**Verify:** `cargo nextest run -p occara topology` then `cargo make verify`

**Commit:** ``feat(occara): add per-face mapped meshing``

---

### Task 1.5: Fallible wire and face building

**Goal:** `Wire::new` and `Wire::face` stop aborting the process on invalid input.
OCCT throws `StdFail_NotDone` when wire edges do not connect (`make_wire.Wire()`,
`shape.cpp:227`) or when a face is built from an open wire (`shape.cpp:237`). Only
`Result`-returning bridge functions translate exceptions; for everything else a throw
is `std::terminate` on native and an abort on WASM. Both paths are reachable through
valid `EditSketch` transactions today (two disconnected line primitives), and phase 2's
`StepError` surfacing cannot catch an abort.

**Files:** all five Recipe A layers, extend `crates/occara/tests/topology.rs`.

**Steps:**

- [ ] Follow the `FilletBuilder_build` pattern (the only fallible bridge function,
  `ffi.rs:263`): `Wire_create` and `Wire_face` return `Result<UniquePtr<...>>`, with
  exception-to-`cxx::Result` translation only at the FFI wrapper in
  `cxx_wrapper.hpp`. Check `IsDone()` where the maker exposes it instead of relying
  on the throw.
- [ ] Rust: `Wire::new` returns `Result<Self, WireError>` and `Wire::face` returns
  `Result<Face, FaceError>` (`thiserror`, one enum per operation, full-sentence
  messages). Update callers: `make_bottle.rs` uses `expect` with the invariant
  stated; the modeling-module walk skips the sketch step on error (matching its
  current silent behavior until phase 2 turns walk failures into `StepError`s).
- [ ] Tests: two disconnected edges make `Wire::new` return an error; an open wire
  makes `face()` return an error. Cover the failure path on native and WASM
  (the Recipe A rule for new fallible wrappers).

**Acceptance criteria:**
- [ ] A sketch step with two disconnected lines walks without aborting the process.

**Verify:** `cargo nextest run -p occara` then `cargo make verify`

**Commit:** ``feat(occara): make wire and face building fallible``

---

## Phase exit criteria

- [ ] All five tasks committed, `cargo make verify` green.
- [ ] No behavior change in the running app (`cargo run -p cadara` still shows the
      filleted animated box).
