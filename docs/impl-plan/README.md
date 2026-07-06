# CADara Implementation Plan: From Demo to Working Parametric CAD

> **For agentic workers:** Execute one phase document at a time, one task at a time, in order.
> Every task ends with a passing `cargo make verify` and one commit. Tasks use checkbox
> (`- [ ]`) syntax so progress can be tracked by editing this directory.

**Goal:** Turn the current tech demo (hardcoded sketch, animated extrude, whole-body fillet)
into a minimal but real parametric CAD application: draw a constrained sketch, select one or
more enclosed regions, extrude (add or cut), fillet picked edges, edit any earlier step and
have downstream references survive, save and load.

**Architecture:** The existing base architecture is kept unchanged: `project` (change log +
views + transactions), `module`/`modeling-module` (data + deterministic transactions),
`computegraph` + `viewport` (per-frame scene graph with caching), `occara` (safe OpenCASCADE
wrapper). All new functionality slots into these systems. Two new capabilities cut across
everything: a topological naming system (stable references to faces/edges/vertices across
rebuilds) and a 2D constraint solver (parametric sketches).

**Tech stack:** Rust, OpenCASCADE (via occara/cxx), iced 0.14, wgpu, glam. One new
dependency: `nalgebra` (sketch solver linear algebra, MIT license). One optional later:
`rfd` (native file dialogs, MIT).

**User decisions (already made):**
- Plan lives in `docs/impl-plan/`, written for a less capable implementing agent.
- Topological naming and parametric sketches with multi-region selection are required.
- The base architecture (project/module/computegraph/viewport/occara) stays.

**Decisions made by this plan (record of rationale):**
- **Solver runs UI-side, never inside `DataSection::apply`.** Persistent data always stores
  explicit point coordinates. When the user drags or edits a dimension, the UI runs the
  solver and commits plain `MovePoint` transactions with the solved coordinates. `apply`
  stays trivially deterministic, which the replay-based project log and future CRDT
  collaboration require (a solver inside `apply` would risk cross-platform float divergence).
- **Topological naming = semantic name graph + history remapping.** Features name the
  subshapes they create by why they exist and which earlier named topology caused them
  to exist. Kernel history (`Modified`/`Generated`/`IsDeleted`) maps those semantic names
  to live B-Rep subshapes during the walk. A name may resolve to several live fragments
  after a split; user references add a selector, adjacency, and geometric fingerprint to
  choose one fragment or intentionally target all fragments.
- **Selectable topology must be named.** `Unnamed` topology is allowed only as an internal
  diagnostic during development. Anything the UI can persistently select (faces, edges,
  vertices, regions) must have a semantic, non-`Unnamed` name or the build fails a test.
- **Profile identity = 2D curve fragments + loops + regions.** Sketch regions are not
  inferred only from OCCT faces. A dedicated profile module splits sketch curves into
  fragments, builds loops and regions, attributes each boundary fragment to its source
  sketch entity, and only then asks OCCT to create planar faces.
- **Region identity = profile region + probe point + boundary fragments.** A selected
  sketch region stores the profile region's semantic identity, the 2D point the user
  clicked, and the set of bounding curve fragments at selection time. Resolution tries the
  semantic region first, then containment of the probe, then boundary-fragment overlap.
- **Picking = CPU ray casting** against per-face triangle ranges. No GPU readback, so it
  works identically on native and WASM.
- **Selection lives in the viewport plugin's state** (read by the app through a typed
  accessor); sketch-mode context (active sketch, active tool) lives in `SessionData`.
  Project-level shared selection is deferred until collaboration needs it.

---

## Current state (verified against code, 2026-07)

| Area | State |
|------|-------|
| `crates/modeling-module` | `Step { id, name, operation }` list; ops: Sketch (Line/Circle/Arc primitives, no constraints, single wire → one face), Extrude (by sketch id), Fillet (**index-based** `FaceRef`/`EdgeRef`, the thing to replace). Rebuild = `PersistentData::shape()` walking steps. Errors silently swallowed. |
| `crates/occara` | Points/curves/surfaces, `Shape` with fuse/subtract/intersect/fillet/shell/extrude, edge+face iterators, whole-shape `mesh()` (positions + indices only). **No** vertex iterator, shape history, per-face mesh mapping, region building, or geometric queries. `TKBO` already linked. |
| `crates/project` | Working change log, `ProjectView`, `ChangeBuilder`, `TrackedProjectView` (access recording for cache invalidation), serde. Branching/undo partially implemented (tests exist). |
| `crates/viewport` + `computegraph` | Working plugin pipeline, cached scene graph, single mesh render node, camera orbit/pan/zoom. **No picking, no 2D overlay, no per-face identity in meshes.** |
| `crates/cadara` | Demo app: hardcoded square sketch + extrude + fillet, tick-driven depth animation, no UI besides the viewport. |
| `crates/workspace` | `Tool`/`Toolgroup` are empty placeholders. |

## Phases

| # | Document | Delivers | Depends on |
|---|----------|----------|------------|
| 1 | [01-occara-topology.md](01-occara-topology.md) | Subshape identity, vertex iterator, geometric queries, shape-history API, per-face mapped meshing, fallible wire/face building | nothing |
| 2 | [02-topological-naming.md](02-topological-naming.md) | `TopoName`/`NameRegistry`, walk rework producing `BuiltModel`, name-based fillet, step errors | 1 |
| 3 | [03-sketch-solver.md](03-sketch-solver.md) | New `sketch-solver` crate (LM solver, constraints, DoF diagnostics), point/entity/constraint sketch data model | nothing (parallel to 1 to 2) |
| 4 | [04-sketch-regions.md](04-sketch-regions.md) | 2D profile graph, planar region detection, `RegionSelection` on extrude, multi-area profiles | 1, 2, 3 |
| 5 | [05-viewport-picking.md](05-viewport-picking.md) | Mapped meshes in the scene graph, ray picking, hover/selection state + highlighting | 1, 2 |
| 6 | [06-sketch-editing.md](06-sketch-editing.md) | Sketch mode: draw/drag/constrain in the viewport, region click-selection, snapping | 3, 4, 5 |
| 7 | [07-feature-ui-and-persistence.md](07-feature-ui-and-persistence.md) | Feature tree, parameter panels, error surfacing, save/load, undo | all |
| 8 | [08-small-part-features.md](08-small-part-features.md) | STEP export, datum/face sketch planes, chamfer, hole, shell, revolve, patterns, sketch cleanup tools, repair UI | all |

Suggested order: 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8. Phase 3 is independent of 1 and 2 and may be
done first or in parallel.

## Preliminary fix (do before phase 1)

- [ ] `ChangeBuilder::append` (`crates/project/src/lib.rs:367`) has an inverted guard: it
  rejects builders from the same project and merges builders from different projects,
  the opposite of its doc comment and error message. Negate the condition and add a
  regression test in `crates/project/tests/undo_redo.rs` asserting that two appended
  builders applied together undo as one unit. No plan task calls `append` today; fix it
  before anything does.

**Commit:** ``fix(project): correct inverted guard in `ChangeBuilder::append` ``

## Working conventions (read once, apply always)

- Run `cargo make verify` before every commit. It must pass (tests, clippy `-D warnings`,
  docs, fmt, typos, cargo-deny).
- Run a single test with `cargo nextest run -p <crate> <testname>`.
- Commits: Conventional Commits with crate-folder scope, subject-only, imperative,
  backticks for identifiers. Example: ``feat(occara): expose shape operation history``.
  One task = one commit (a task may say otherwise). Every commit compiles.
- Tests live in `tests/` integration directories split by concern. **Never** add inline
  `#[cfg(test)] mod tests`. Shared fixtures go in `tests/common/`.
- Every new crate `lib.rs` starts with the standard lint header:
  ```rust
  #![warn(clippy::nursery)]
  #![warn(clippy::pedantic)]
  #![allow(clippy::module_name_repetitions)]
  #![allow(clippy::cognitive_complexity)]
  ```
- Errors: `thiserror`, one enum per fallible operation, messages are full capitalized
  sentences. No `anyhow` in public APIs.
- `expect()` messages state the invariant relied on, not "should never happen".
- Public types are `Send + Sync`; crates exposing shared types keep a
  `tests/thread_safety.rs` and new such types get added there.
- New dependencies must have licenses on the `deny.toml` allowlist, `cargo make verify`
  runs cargo-deny and will tell you.
- Do not open PRs, push, or comment on GitHub. Work on a local branch
  (`feat/kebab-description`), let the user handle publishing.

## Recipe A: adding an occara wrapper (used by phases 1, 4, 7, 8)

occara exposes OpenCASCADE through four layers. To add functionality, touch all four, in
this order, following an existing symbol (`Shape::fuse` is a good template):

1. **`crates/occara/include/shape.hpp`** (or `geom.hpp`): declare a struct or member
   function in namespace `occara::shape`. Structs hold OCCT values directly
   (`struct Shape { TopoDS_Shape shape; ... };`). Add needed OCCT `#include`s here.
2. **`crates/occara/cpp/shape.cpp`**: implement it. Do not let raw OCCT exceptions
   escape through arbitrary C++ code. For fallible OCCT algorithms, check `IsDone()`
   where available and signal failure through explicit status or the cxx `Result`
   mechanism (see `FilletBuilder_build` which returns `Result<UniquePtr<Shape>>` in
   `ffi.rs`). Exception-to-`cxx::Result` translation is allowed only at the FFI wrapper
   boundary, never as internal control flow, and new fallible wrappers that use it must
   have native and WASM coverage for the failure path.
3. **`crates/occara/include/cxx_wrapper.hpp`**: add an inline free function named
   `Type_method(...)` that adapts the C++ API for cxx (return
   `std::unique_ptr<T>` for opaque types, take `const T&` or `T&` refs).
4. **`crates/occara/src/ffi.rs`**: declare the function inside the `#[cxx::bridge]`
   block with `#[namespace = "occara::shape"]`. Opaque types are declared once at the top.
5. **`crates/occara/src/shape.rs`**: add the safe Rust method on the wrapper type
   (`pub struct Shape(pub(crate) cxx::UniquePtr<ffi::Shape>)`), with `#[must_use]`,
   `Clone` via an explicit `Type_clone` FFI function, a `Debug` impl, and
   `unsafe impl Send/Sync` with the standard SAFETY comments (copy an existing pair).
6. Add an integration test in `crates/occara/tests/`.

C++ autocomplete: `cd crates/occara && touch cpp && bear -- cargo build` regenerates
`compile_commands.json`.

## Recipe B: adding a computegraph scene node (used by phases 5, 6)

```rust
#[derive(Clone, Debug, PartialEq)]
pub struct MyNode { /* config, compared for caching */ }

#[node(MyNode)]                    // or  #[node(MyNode -> !)] to opt out of caching,
fn run(&self, a: &InType) -> Out { //     or  #[node(MyNode -> (x, y))] for multiple outputs
    /* pure function of self + inputs */
}
```

Input parameter names become ports: `node.input_a()`. Wire with
`graph.connect(from.output(), to.input_a())`. Output types implementing `PartialEq` are
cached automatically; render nodes and nodes returning non-`PartialEq` types use `-> !`.
Nodes are added to the scene graph in `crates/modeling-workspace/src/viewport.rs` and
implemented in `crates/modeling-workspace/src/viewport/scene_nodes.rs`.
One node output may feed multiple consumers.

Caution: `ProjectState` (`crates/viewport/src/pipeline.rs`) panics when a clone of it
is dereferenced (`ProjectState::Cloned` exists only for cache comparisons). Inside
`run()`, read what you need from it and put the extracted data in your output type;
never store `ProjectState` itself in a node output or state.

## Recipe C: adding a transaction to modeling-module (used by phases 2, 3, 4, 5, 6)

1. Add a variant to the relevant `*Change` enum (for example `SketchChange` in
   `crates/modeling-module/src/operation/sketch.rs`) or to `ModelingTransaction` in
   `persistent_data.rs`. All args types derive
   `Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize` (hand-write `Eq`/`Hash`
   over `f64::to_bits()` where floats are involved, existing code shows the pattern).
2. Handle it in the matching `apply` / `apply_change`. `apply` must be deterministic,
   total (no panics for any input, ignore ids that do not resolve), and idempotent where
   the existing code is (Create ignores duplicate ids).
3. Add a case to `undo_history_name` (short human string, max ~20 chars).
4. Extend the CRUD tests in `crates/modeling-module/tests/`.

Session-data transactions work the same way but on `session_data.rs` and are applied with
`TrackedDataView::apply_session`.

## Glossary

- **B-Rep**: boundary representation. A solid described by its faces, edges, vertices.
- **Subshape**: any face/edge/vertex belonging to a shape.
- **TShape identity / `IsSame`**: OpenCASCADE shapes are handles. Two `TopoDS_Shape`s are
  "the same" if they share the underlying `TShape` and location (orientation may differ).
- **Shape history**: OCCT modeling algorithms report, per input subshape, the list of
  result subshapes that were `Modified` from it or `Generated` by it, and whether it was
  deleted. This is the raw material of topological naming.
- **Topological naming problem**: user references ("fillet this edge") must survive
  upstream edits that recreate the whole B-Rep. Index-based references break; names
  derived from the operations that created the subshape do not.
- **Semantic name graph**: a graph of stable names where each feature-created name records
  the named topology that caused it to exist. This supports chains such as "edge on a
  chamfer on an extrude from a face generated by an earlier extrude from a sketch."
- **Profile graph**: the 2D representation of a sketch after intersections are split into
  curve fragments and assembled into loops and enclosed regions. It is the source of
  persistent region identity.
- **Region / profile**: a closed 2D area enclosed by sketch curves. One sketch can contain
  several (overlapping circles form three regions).
- **DoF**: degrees of freedom of a sketch. 0 = fully constrained.
- **LM**: Levenberg-Marquardt, damped least-squares iteration used to solve constraints.
- **Walk**: `modeling-module`'s sequential replay of steps producing the final shape.
