# Phase 3: Parametric Sketches and Constraint Solver

**Goal:** A new `sketch-solver` crate (2D geometric constraint solving via damped least
squares) and a reworked sketch data model in `modeling-module`: shared points, entities
referencing points, constraints. After this phase a sketch is parametric: change a
dimension, re-solve, rebuild.

**Depends on:** nothing in phases 1 to 2 (pure 2D math + data model). Do not start 6
without it.

**Placement decision (from README):** the solver is **never** called inside
`DataSection::apply`. Persistent data stores explicit coordinates. The UI solves and then
commits `MovePoint` transactions. This keeps replay deterministic across platforms.

**Solver design decision:** constraints provide *residual functions only*. The Jacobian is
computed numerically (central differences). This trades a little speed for a large
robustness and implementation-simplicity win at sketch scale (tens to hundreds of
variables). Analytic derivatives are a later optimization, not part of this plan.

**File structure:**
- Create: `crates/sketch-solver/Cargo.toml`, `src/lib.rs` (public API + docs),
  `src/system.rs` (variables, handles), `src/constraint.rs` (residuals),
  `src/solve.rs` (LM loop, diagnostics)
- Create: `crates/sketch-solver/tests/solving.rs`, `tests/diagnostics.rs`,
  `tests/thread_safety.rs`
- Rewrite: `crates/modeling-module/src/operation/sketch.rs` (new data model)
- Create: `crates/modeling-module/src/operation/sketch_solve.rs` (Sketch ↔ solver mapping)
- Modify: `crates/modeling-module/src/persistent_data.rs` (edge building from entities),
  `crates/cadara/src/lib.rs` (demo sketch), tests in `crates/modeling-module/tests/`

---

### Task 3.1: Crate scaffold and variable system

**Goal:** `sketch-solver` compiles in the workspace with points, scalar variables, and
handles.

**Files:** create the crate; modify root `Cargo.toml` (workspace members +
`sketch-solver = { path = "crates/sketch-solver" }` under `[workspace.dependencies]`,
plus `nalgebra = "0.34"`).

**Steps:**

- [x] `crates/sketch-solver/Cargo.toml`:

```toml
[package]
name = "sketch-solver"
version.workspace = true
authors.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
nalgebra = { workspace = true }
```

  (Match the `.workspace = true` key set of an existing crate, for example
  `crates/module/Cargo.toml`, exactly.)

  nalgebra is MIT licensed (well within the `deny.toml` allowlist, verify runs
  cargo-deny). No serde needed: solver types are transient, never persisted.

- [x] `src/lib.rs` with the standard lint header and crate docs containing a runnable
  doctest (rectangle example from task 3.3). `src/system.rs`:

```rust
/// Handle to a 2D point variable pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointHandle(pub(crate) usize);

/// Handle to a scalar variable (radius, angle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScalarHandle(pub(crate) usize);

#[derive(Debug, Clone, Default)]
pub struct System {
    /// Flat variable vector, points occupy two consecutive slots.
    vars: Vec<f64>,
    /// Var indices that must not move (fixed points, driven scalars).
    frozen: Vec<bool>,
    constraints: Vec<Constraint>,
}

impl System {
    #[must_use] pub fn new() -> Self;
    pub fn add_point(&mut self, x: f64, y: f64) -> PointHandle;
    pub fn add_fixed_point(&mut self, x: f64, y: f64) -> PointHandle;
    pub fn add_scalar(&mut self, value: f64) -> ScalarHandle;
    pub fn constrain(&mut self, c: Constraint);
    #[must_use] pub fn point(&self, h: PointHandle) -> (f64, f64);
    #[must_use] pub fn scalar(&self, h: ScalarHandle) -> f64;
}
```

  Internally a `PointHandle(i)` owns `vars[2*i_offset .. 2*i_offset+2]`; simplest
  correct layout: keep a parallel `Vec<usize>` mapping handle index to first var slot
  so points and scalars can interleave. Frozen variables stay in `vars` but are
  excluded from the solve vector (see task 3.3), which keeps residual code uniform.

**Acceptance criteria:**
- [x] Workspace builds; `cargo make verify` passes with the new crate (docs lint means
      every public item above needs a doc comment).

**Verify:** `cargo make verify`

**Commit:** ``feat(sketch-solver): add crate with variable system``

---

### Task 3.2: Constraints and residuals

**Goal:** The full constraint vocabulary with exact residual formulas.

**Files:** `crates/sketch-solver/src/constraint.rs`.

**Steps:**

- [x] Define (P = `PointHandle`, S = `ScalarHandle`):

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// p == q (two equations).
    Coincident(PointHandle, PointHandle),
    /// a.y == b.y
    Horizontal(PointHandle, PointHandle),
    /// a.x == b.x
    Vertical(PointHandle, PointHandle),
    /// |p - q| == value
    Distance(PointHandle, PointHandle, f64),
    /// |point - center| == scalar  (circle/arc membership)
    PointAtRadius { center: PointHandle, point: PointHandle, radius: ScalarHandle },
    /// scalar == value  (driven dimension)
    ScalarValue(ScalarHandle, f64),
    /// r1 == r2
    EqualScalar(ScalarHandle, ScalarHandle),
    /// Signed distance of point to infinite line ab == 0.
    PointOnLine { point: PointHandle, a: PointHandle, b: PointHandle },
    /// cross(dir(a), dir(b)) == 0
    Parallel { a: (PointHandle, PointHandle), b: (PointHandle, PointHandle) },
    /// dot(dir(a), dir(b)) == 0
    Perpendicular { a: (PointHandle, PointHandle), b: (PointHandle, PointHandle) },
    /// Signed angle from a to b == radians (wrapped to (-pi, pi]).
    Angle { a: (PointHandle, PointHandle), b: (PointHandle, PointHandle), radians: f64 },
    /// |a1 - a0| == |b1 - b0|
    EqualLength { a: (PointHandle, PointHandle), b: (PointHandle, PointHandle) },
    /// Distance from circle center to infinite line == radius.
    TangentLineCircle { a: PointHandle, b: PointHandle, center: PointHandle, radius: ScalarHandle },
    /// |c1 - c2| == r1 + r2 (external) or |r1 - r2| (internal).
    TangentCircles { c1: PointHandle, r1: ScalarHandle, c2: PointHandle, r2: ScalarHandle, internal: bool },
    /// q is the mirror of p across line ab (two equations).
    Symmetric { p: PointHandle, q: PointHandle, a: PointHandle, b: PointHandle },
    /// p is the midpoint of ab (two equations).
    Midpoint { p: PointHandle, a: PointHandle, b: PointHandle },
    /// Soft pull of p toward a target with small weight, used for dragging.
    Drag { p: PointHandle, target: (f64, f64), weight: f64 },
}
```

- [x] Residual evaluation, one function, exact formulas (`d(u,v) = v - u`,
  `cross((x1,y1),(x2,y2)) = x1*y2 - y1*x2`, `dot` standard, `len` Euclidean):

```rust
impl Constraint {
    /// Number of equations this constraint contributes.
    #[must_use] pub fn arity(&self) -> usize; // 2 for Coincident/Symmetric/Midpoint/Drag, else 1

    /// Writes `arity` residual values into `out`. Reads variables through `sys`.
    pub fn residuals(&self, sys: &System, out: &mut Vec<f64>);
}
```

  | Variant | Residual(s) |
  |---|---|
  | Coincident | `px - qx`, `py - qy` |
  | Horizontal | `ay - by` |
  | Vertical | `ax - bx` |
  | Distance | `len(q - p) - value` |
  | PointAtRadius | `len(point - center) - radius` |
  | ScalarValue | `scalar - value` |
  | EqualScalar | `r1 - r2` |
  | PointOnLine | `cross(b - a, p - a) / max(len(b - a), 1e-12)` |
  | Parallel | `cross(a1 - a0, b1 - b0) / (max(len_a,1e-12) * max(len_b,1e-12))` |
  | Perpendicular | `dot(a1 - a0, b1 - b0) / (max(len_a,1e-12) * max(len_b,1e-12))` |
  | Angle | `wrap(atan2(cross(da, db), dot(da, db)) - radians)` with `wrap` into `(-pi, pi]` |
  | EqualLength | `len(a1 - a0) - len(b1 - b0)` |
  | TangentLineCircle | `abs(cross(b - a, c - a)) / max(len(b - a), 1e-12) - radius` |
  | TangentCircles | `len(c2 - c1) - (r1 + r2)` or `len(c2 - c1) - abs(r1 - r2)` |
  | Symmetric | `cross(b - a, (p + q)/2 - a) / max(len(b-a),1e-12)`, `dot(b - a, p - q) / max(len(b-a),1e-12)` |
  | Midpoint | `px - (ax + bx)/2`, `py - (ay + by)/2` |
  | Drag | `weight * (px - tx)`, `weight * (py - ty)` |

  Normalizations (the `/ max(len, 1e-12)` terms) keep residual magnitudes comparable
  across constraint types; keep them exactly as written.

**Acceptance criteria:**
- [x] A unit-style integration test `tests/solving.rs::residuals_are_zero_on_satisfied_configurations`
      constructs each constraint in an exactly-satisfied configuration and asserts every
      residual is `< 1e-12` (one assert per variant, all 17).

**Verify:** `cargo nextest run -p sketch-solver` then `cargo make verify`

**Commit:** ``feat(sketch-solver): add constraint residuals``

---

### Task 3.3: Levenberg-Marquardt solve

**Goal:** `System::solve` moves free variables until all residuals vanish.

**Files:** `crates/sketch-solver/src/solve.rs`, tests in `tests/solving.rs`.

**Steps:**

- [x] Public API:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveStatus {
    /// All residuals below tolerance.
    Converged,
    /// Solver stalled with residuals remaining: constraints contradict each other.
    Inconsistent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolveResult {
    pub status: SolveStatus,
    pub iterations: usize,
    /// Infinity norm of the final residual vector.
    pub residual: f64,
}

impl System {
    pub fn solve(&mut self) -> SolveResult;
}
```

- [x] Algorithm (implement exactly; `n` = number of unfrozen variables, `m` = total
  residual count, `DMatrix`/`DVector` from nalgebra):

  1. Collect the free-variable index list `free: Vec<usize>` (skip frozen slots).
     If `free` is empty or there are no constraints, return `Converged` immediately.
  2. `r = residual_vector()` (length `m`, `Drag` rows included).
  3. Numeric Jacobian `J` (m x n), central differences per free variable `j`:
     `h = 1e-7 * max(1.0, vars[j].abs())`, perturb, re-evaluate the full residual
     vector both ways, column `j` = `(r_plus - r_minus) / (2h)`. Restore the variable
     exactly (store the original, assign it back, do not accumulate `+h - 2h + h`).
  4. LM loop, `lambda = 1e-3`, max 200 iterations:
     - `a = J^T J + lambda * I`, `g = J^T r`
     - solve `a * step = -g` via `a.cholesky()`; if Cholesky fails multiply `lambda`
       by 10 and retry the iteration (counts as an iteration)
     - apply `step` to the free variables, compute new residuals
     - if `new_norm < old_norm`: accept, `lambda = (lambda / 10).max(1e-12)`,
       recompute `J`
     - else: revert, `lambda *= 10`; if `lambda > 1e10` stop
     - stop when `r.amax() < 1e-10` (converged) or iteration cap hit
  5. Status: converged tolerance met → `Converged`, else `Inconsistent`.

- [x] Tests in `tests/solving.rs` (assert both status and geometry, tolerance `1e-8`):

```rust
#[test] fn solves_rectangle_from_rough_input() {
    // 4 points roughly rectangular but noisy (for example (0,0.1), (2.1,0), (1.9,0.9), (0.2,1.0)),
    // p0 fixed. Constraints: Horizontal(p0,p1), Horizontal(p3,p2),
    // Vertical(p0,p3), Vertical(p1,p2), Distance(p0,p1,2.0), Distance(p0,p3,1.0).
    // After solve: p1 == (2,0.?)... assert p1.y == p0.y, p3.x == p0.x,
    // len(p1-p0) == 2.0, len(p3-p0) == 1.0.
}
#[test] fn tangent_circle_to_line() {
    // horizontal line via two fixed points (0,0),(4,0), circle center starts at (1.0,2.3),
    // radius scalar starts 1.0. Constraints: ScalarValue(r,1.0),
    // TangentLineCircle. After solve: center.y == 1.0 (up to sign, pin with an
    // extra PointOnLine-style setup or assert abs(center.y) == 1.0).
}
#[test] fn contradictory_distances_report_inconsistent() {
    // p0 fixed at origin, p1 free. Distance(p0,p1,1.0) and Distance(p0,p1,2.0)
    // -> status Inconsistent, residual > 0.1.
}
#[test] fn arc_membership_keeps_endpoints_on_circle() {
    // center fixed, radius scalar driven to 1.0, two points with PointAtRadius,
    // plus Distance between them 1.9 -> both end up 1.0 from center.
}
```

- [x] `tests/thread_safety.rs`: `System`, `SolveResult` are `Send + Sync`
  (compile-time assert).

**Acceptance criteria:**
- [x] All solving tests green in < 1s total (numeric Jacobian at this scale is fast; if
      slow, the residual function is allocating, fix that by reusing buffers).

**Verify:** `cargo nextest run -p sketch-solver` then `cargo make verify`

**Commit:** ``feat(sketch-solver): add Levenberg-Marquardt solver``

---

### Task 3.4: Diagnostics (degrees of freedom)

**Goal:** Report under/over-constraint so the UI can show sketch status.

**Files:** `crates/sketch-solver/src/solve.rs`, tests `tests/diagnostics.rs`.

**Steps:**

- [ ] API:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintState {
    UnderConstrained { dof: usize },
    FullyConstrained,
    /// Constraints are consistent but some are redundant.
    Redundant,
}

impl System {
    /// Call after a converged solve.
    #[must_use] pub fn analyze(&self) -> ConstraintState;
}
```

  Implementation: build `J` at the current variable values (same numeric routine).
  `rank = J.col_piv_qr().rank(1e-8)` (nalgebra `ColPivQR::rank` takes an epsilon).
  `dof = n - rank`. If `dof > 0` → `UnderConstrained { dof }`. Else if `m > rank`
  → `Redundant`, else `FullyConstrained`. Exclude `Drag` rows from this Jacobian.

- [ ] Tests: the rectangle of task 3.3 without the two distance constraints reports
  `UnderConstrained { dof: 2 }` (two lengths free); with them, and one corner fixed,
  `FullyConstrained`; adding `EqualLength` of two opposite sides on top reports
  `Redundant`.

**Acceptance criteria:**
- [ ] The three diagnostic tests pass with the exact expected variants.

**Verify:** `cargo nextest run -p sketch-solver diagnostics` then `cargo make verify`

**Commit:** ``feat(sketch-solver): report degrees of freedom``

---

### Task 3.5: New sketch data model in modeling-module

**Goal:** Sketches become points + entities + constraints with new transactions. This is
a breaking rewrite of `operation/sketch.rs` (pre-release software, no migration needed).

**Files:** rewrite `crates/modeling-module/src/operation/sketch.rs`; modify
`persistent_data.rs` (edge building), `crates/cadara/src/lib.rs` (`square_xy`);
rewrite `crates/modeling-module/tests/sketch_changes.rs`; adjust the other
modeling-module tests that construct sketches.

**Steps:**

- [ ] New data model (keep `Plane` and `Point2D` as they are):

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sketch {
    pub plane: Plane,
    pub points: Vec<(Uuid, SketchPoint)>,
    pub entities: Vec<(Uuid, SketchEntity)>,
    pub constraints: Vec<(Uuid, SketchConstraint)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SketchPoint {
    pub pos: Point2D,
    /// Anchored points are excluded from solving.
    pub fixed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchEntity {
    /// References two point ids.
    Line { start: Uuid, end: Uuid },
    Circle { center: Uuid, radius: f64 },
    /// Counterclockwise from start to end around center. Radius is implied by
    /// |start - center|; the solver keeps |end - center| equal to it.
    Arc { center: Uuid, start: Uuid, end: Uuid },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchConstraint {
    Coincident { a: Uuid, b: Uuid },                 // two points
    Horizontal { line: Uuid },
    Vertical { line: Uuid },
    Distance { a: Uuid, b: Uuid, value: f64 },       // two points
    Radius { entity: Uuid, value: f64 },             // circle or arc
    Parallel { a: Uuid, b: Uuid },                   // two lines
    Perpendicular { a: Uuid, b: Uuid },
    Angle { a: Uuid, b: Uuid, radians: f64 },
    EqualLength { a: Uuid, b: Uuid },
    Tangent { a: Uuid, b: Uuid },                    // line+circle/arc or two circles/arcs
    PointOnEntity { point: Uuid, entity: Uuid },
    Symmetric { a: Uuid, b: Uuid, axis: Uuid },      // two points, line axis
    Midpoint { point: Uuid, line: Uuid },
}
```

  Float-bearing types get manual `Eq`/`Hash` via `to_bits()` (existing pattern).

- [ ] New `SketchChange` (replaces the old one entirely):

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchChange {
    SetPlane(Plane),
    AddPoint { id: Uuid, point: SketchPoint },
    MovePoint { id: Uuid, pos: Point2D },
    SetPointFixed { id: Uuid, fixed: bool },
    /// Also deletes entities referencing the point and constraints referencing
    /// those entities or the point (cascade, in list order).
    DeletePoint { id: Uuid },
    AddEntity { id: Uuid, entity: SketchEntity },
    /// Also deletes constraints referencing the entity.
    DeleteEntity { id: Uuid },
    SetCircleRadius { id: Uuid, radius: f64 },
    AddConstraint { id: Uuid, constraint: SketchConstraint },
    DeleteConstraint { id: Uuid },
    /// Updates the value of Distance/Radius/Angle constraints, ignored for others.
    SetConstraintValue { id: Uuid, value: f64 },
}
```

  `apply_change` rules (all total, deterministic, duplicate-id Adds ignored like the
  old code): implement each match arm with linear scans over the vecs. Cascades delete
  in a fixed order: constraints first, then entities, then the point.
  `undo_history_name` gets one short label per variant ("Add point", "Move point", ...).

- [ ] **Solver mapping**, new file `operation/sketch_solve.rs`:

```rust
/// Positions and radii after solving. Never applied automatically; the UI
/// turns this into MovePoint/SetCircleRadius transactions.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedSketch {
    pub status: sketch_solver::SolveStatus,
    pub state: Option<sketch_solver::ConstraintState>, // Some when converged
    pub positions: Vec<(Uuid, Point2D)>,
    pub radii: Vec<(Uuid, f64)>,     // circle entities
}

/// Builds a solver system from the sketch, optionally with a drag target, and
/// solves it.
#[must_use]
pub fn solve_sketch(sketch: &Sketch, drag: Option<(Uuid, Point2D)>) -> SolvedSketch;
```

  Mapping rules:
  - each `SketchPoint` → `add_point`/`add_fixed_point`, keep a `Uuid → PointHandle` map
  - each `Circle` → one `add_scalar(radius)`
  - each `Arc` → one `add_scalar(|start - center|)` plus two `PointAtRadius`
    constraints (start and end)
  - constraint translation is mechanical; `Radius` on an arc targets the arc's scalar,
    `Tangent` dispatches on the two entity kinds
    (line+circle → `TangentLineCircle`, circle+circle → `TangentCircles`
    with `internal: false`; other combinations are ignored with a
    `debug_assert!(false, "unsupported tangent pair")`)
  - `PointOnEntity` on a line → `PointOnLine`, on a circle/arc → `PointAtRadius` with
    that entity's scalar
  - a drag becomes `Constraint::Drag { weight: 0.05 }`
  - constraints referencing missing ids are skipped (data may be mid-edit)

- [ ] **Walk update** in `persistent_data.rs`: `build_edge` is replaced by entity-based
  building. Positions come straight from `sketch.points` (already solved by the UI):

```rust
fn entity_edge(sketch: &Sketch, entity: &SketchEntity, plane: Plane) -> Option<Edge> {
    // Line: Edge::line(lift(start), lift(end)), None if either id is missing
    //       or the two points coincide within 1e-12.
    // Circle: Edge::circle(lift(center), plane_normal(plane), radius), None if r <= 1e-12.
    // Arc: three-point arc. mid angle = start_angle + ccw_sweep/2 where
    //      ccw_sweep = (end_angle - start_angle).rem_euclid(TAU), radius = |start-center|.
    //      None if radius <= 1e-12 or the sweep is degenerate (start and end within
    //      1e-12 of each other), because GC_MakeArcOfCircle throws on collinear or
    //      coincident points and that throw aborts the process (see task 1.5).
    //      Edge::arc_of_circle(lift(start), lift(mid), lift(end)).
}
```

  Unresolvable entities add a `StepError` (phase 2) naming the sketch step.

  Keep the phase 2 naming adapter working across this rewrite:
  `CurveFragmentKey.entity` now carries the entity id and the walk's
  `boundary_edges` attribution matches entities instead of primitives.

- [ ] Update `square_xy()` in `crates/cadara/src/lib.rs` to the new model: 4 points
  (one fixed), 4 lines sharing them, constraints `Horizontal`, `Vertical`,
  `Distance(1.0)` twice. Update every modeling-module test that constructs sketches.

- [ ] Rewrite `tests/sketch_changes.rs` for the new transactions: add/move/delete point,
  cascade rules (deleting a corner point removes both lines and their constraints),
  duplicate-add idempotence, `SetConstraintValue` on a `Distance`.
  Add `tests/sketch_solving.rs`: build the square sketch, corrupt one point by
  `MovePoint`, run `solve_sketch(None)`, assert `positions` restores the square within
  `1e-8` and `state == Some(FullyConstrained)`.

**Acceptance criteria:**
- [ ] All modeling-module tests green, demo app runs and still shows the box
      (`cargo run -p cadara`).
- [ ] `solve_sketch` restores a perturbed fully-constrained square.

**Verify:** `cargo nextest run -p modeling-module && cargo nextest run -p cadara`
then `cargo make verify`

**Commit:** two commits:
1. ``feat(sketch-solver,modeling-module): rework sketches to points, entities and constraints``
2. (if the walk/error changes are separable) ``refactor(modeling-module): build sketch edges from entities``

---

## Phase exit criteria

- [ ] A fully-constrained sketch re-solves to the same geometry after perturbation.
- [ ] Contradictory constraints are reported, not silently absorbed.
- [ ] No solver calls anywhere inside `DataSection::apply`
      (`grep -rn "solve" crates/modeling-module/src/persistent_data.rs` is empty).
