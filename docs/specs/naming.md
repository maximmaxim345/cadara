# Stable names: every subshape named, stable keys, repair by neighbors

Scope: how the walk names faces, edges and vertices so that everything the
user can see is pickable and picks survive edits. Fallback names, the history
fix for fillets and chamfers, unify same domain after booleans, two-sided
extrudes as one prism, cap names, fragment keys, fingerprint v2, boundary
edge tags, adjacency and repair, trim and region splits.

Builds on: `topo::name` (`TopoName`, `NameTag`, `TopoRef`), `topo::registry`
(`NameRegistry`, `apply_history`), `walk/naming.rs`, `profile.rs`
(`CurveFragmentKey`, `RegionKey`, `RegionRef`), `rich_mesh.rs`.

Not in this spec: hole centers as ids instead of list positions (with Hole),
joint `EdgeEnd { end }` as a vertex reference, hiding cylinder seams
(`feat/pick-polish`).

## Finding: why edges go unnamed

Measured on `feat/naming-edges` at `b4cd0aa3` with a throwaway test that
builds each model and lists every face, edge and vertex without a semantic
name (the same check `meshdump` does in the app).

- Unit box, one vertical edge filleted (radius 0.2): 7 of 15 edges unnamed,
  and they are the 7 edges the fillet does not touch (the other three
  vertical edges and the four cap edges of the two far sides). The trimmed
  cap edges next to the fillet keep their names, `modified` reports them.
  Chamfer gives the same 7. The phase 0 note was right, the "trimmed edges"
  cause was wrong.
- Cause: OCCT's fillet and chamfer builders answer `IsDeleted` true for
  every edge and vertex they leave untouched, while that same edge (same
  `TShape`) is still in the result. Faces answer correctly.
  `NameRegistry::apply_history` asks `is_deleted` first and drops the name.
- Checked: asking "still in the result" before `is_deleted` names all 15
  edges for fillet and chamfer, and the `modeling-module` tests pass with it.
  This is very likely most of the 33 unnamed edges of a test model with
  fillets.

Other gaps, same check:

| Model | Faces unnamed | Edges unnamed | Which |
|---|---|---|---|
| Two-sided and symmetric extrude | 0 of 10 | 4 of 20 | the ring where the two prisms meet, every side face split in two |
| Simple through Hole | 0 of 7 | 1 of 15 | the wall seam |
| Linear pattern of a cut hole | 0 of 9 | 7 of 21 | copy rims, every wall seam |
| Circular pattern of cut holes | 0 of 10 | 10 of 24 | copy rims, every wall seam |
| Mirrored bump (body pattern) | 1 of 15 | 8 of 33 | the copy's bottom face and the copy's edges |
| Full revolve | 2 of 4 | 2 of 6 | both flat ring faces, both seams |
| Shell | 0 of 11 | 12 of 24 | every inner edge |
| Sweep | 0 of 6 | 12 of 12 | all edges |
| Loft | 0 of 6 | 12 of 12 | all edges |

No vertex is named in any model (only Import names vertices). Unnamed edges
draw since `fix/draw-unnamed-edges` but are not pickable, so nothing on a
loft or sweep can be filleted.

## Names

```rust
pub enum NameTag {
    // unchanged: ExtrudeCap, ExtrudeSide, ExtrudeCapEdge, ExtrudeSpineEdge,
    // FaceExtrude*, FilletFace, ChamferFace, HoleWall, ShellInnerFace,
    // SweepSide, LoftSide, PatternInstance, Imported, Inserted, SplitPiece
    /// Face no step names on purpose. Parents: its named neighbor faces.
    FaceAmong { index: u32 },
    /// Edge no step names on purpose. Parents: the two faces it lies between.
    EdgeBetween { index: u32 },
    /// Vertex. Parents: the edges meeting at it.
    VertexOf { index: u32 },
}
pub struct CurveFragmentKey { pub entity: Uuid, pub start: FragmentStart }
pub enum FragmentStart { Own, Cut { by: Uuid, nth: u32 } }
```

Removed: `UnnamedDiagnostic` (and `is_diagnostic`), `FilletBoundaryEdge`,
`ChamferBoundaryEdge`, `HoleRim`. `Fingerprint` gains the geometry (section
8).

## 1. History: a subshape still in the result keeps its name

`apply_history` keeps a subshape that is still in the result before it asks
`is_deleted`. Fixes fillet and chamfer at the source, so the untouched edges
keep their real names (`ExtrudeSpineEdge`, ...), not a fallback.

- Saved format: none.
- User sees: every edge of a filleted or chamfered body pickable again, and
  picks made before the fillet still resolve by name.
- Branch: `feat/naming-edges`.

## 2. Fallback names for every face, edge and vertex

After each step (in `WalkState::apply`, after `separate_solids`) one pass
names what is still unnamed, in this order:

1. Faces: `FaceAmong { index }`, parents the sorted, deduplicated names of
   the neighbor faces that had a name before the pass.
2. Edges: `EdgeBetween { index }`, parents the names of the two faces it
   lies between, sorted. A seam has the same face twice.
3. Vertices: `VertexOf { index }`, parents the sorted names of its edges.

`step` is the step the pass runs after. `index` orders subshapes with equal
parents by fingerprint, so it is positional only among edges that share both
faces (rare). The pass replaces every `name_unclaimed_diagnostics` call.
Fallback names then flow through later history like any other name.

Decisions:
- Remove `UnnamedDiagnostic`: with the pass nothing stays unnamed, and the
  `!is_diagnostic()` filters at every pick site go away.
- Names from faces, not from the kernel history: the two faces identify an
  edge even where a kernel reports no history (loft, sweep, shell inner
  edges, boolean intersection edges like cut rims).
- Faces get a fallback too: the mirrored bump shows a face can stay unnamed
  (its source face was internal to the delta and had no name).
- `rich_mesh` keeps its unnamed path as a guard, `meshdump` must show 0.
- Full revolve: its two flat ring faces come out unnamed although they are
  swept from profile edges. Check `revolve_op`'s `generated` for them first
  and name them as `ExtrudeSide`. The face fallback covers them if that
  history really is missing.

- Saved format: new tags in `NameTag`, `UnnamedDiagnostic` gone (it was
  never stored).
- User sees: every visible edge pickable, on lofts, sweeps, shells, pattern
  copies and cut rims too. Vertices are named for vertex picks.
- Branch: `feat/naming-edges`.

## 3. Pattern copy edges and vertices

`instance_names` names the edges and vertices of each copy like its
faces: `PatternInstance { index }`, kind `Edge` or `Vertex`, parent the source
subshape's name. Copies of whole bodies are named the same way. Copies of
unnamed delta subshapes fall to the pass.

- Saved format: none (the tag exists).
- User sees: copy edges named after their source, so a fillet on a copy
  survives edits like one on the source.
- Branch: `feat/naming-edges`.

## 4. Unify same domain after booleans

After every boolean whose result becomes the body (`fuse_into_body`,
`subtract_from_body`, the hole cut), run OCCT's
`ShapeUpgrade_UnifySameDomain` (faces and edges, no B-spline concatenation)
on the solids the boolean produced, never on other bodies, and remap names through its history. occara gains the call with its history,
never throwing.

When two named faces merge, the merged face carries both names. `name_of`
returns the older one (registration order), so new picks store the older
name and old picks of either name still resolve. Seam edges between them are
deleted with their names.

- Saved format: none.
- User sees: extruding a whole top face gives 6 faces, not 10, and no seam
  ring to pick or to fail a fillet on.
- Branch: `feat/naming-edges`.

## 5. Two-sided and symmetric extrudes as one prism

The region face is moved by `-start` along the normal (a transform whose
history maps the region's boundary edges onto the moved face) and extruded
once by `start + end`. Same for face extrudes. Caps keep their names (Start
at the back, End at the front), side faces and spine edges come out whole.

- Saved format: none.
- User sees: no ring of edges around the middle, one side face per profile
  edge, fillets along the full height work.
- Branch: `feat/naming-edges`.

## 6. Caps named by the stored pick key

`ExtrudeCap { region, side }` takes `region` from the stored `RegionRef.key`
of the pick, not from the region the sketch computes now. A region merged
from several picks takes the key of the earliest pick it covers (list
order). Loft sections (a loft section sketch has exactly one region) use
`RegionKey { sketch, boundary: [], ordinal: 0 }`. `RegionSelection::All`
keeps the current region key, since by position deleting a sibling region
renamed the caps and the body ids. The UI never stores `All`.
Applies to extrude, partial revolve, sweep and loft caps.
A sweep names the cap on the profile's plane the start, since the direction
of the path wire follows the order its curves were drawn in. A sweep saved
without `Sweep::start_on_profile` keeps naming the cap where the path wire
starts the start.

- Saved format: same type, different meaning (no compatibility needed).
- User sees: a notch or any outline edit in the base sketch no longer renames
  the cap, so a sketch on the cap and picks on it keep working.
- Branch: `feat/naming-format`.

## 7. Fragment keys by the cut they start at

`CurveFragmentKey { entity, start }` replaces the running `fragment` index.
`Own` is the fragment starting at the entity's own start point (lines, arcs,
an uncut full circle). `Cut { by, nth }` starts where entity `by` crosses it,
the `nth` crossing by `by` counted from the entity's start. Several entities
crossing at one point: `by` is the smallest id. A cut full circle has only
`Cut` fragments. Sketch pattern families map `by` through the pattern like
`entity` (a copy's cut by a copied entity maps to the source's cut).
Fragments a region joins into one edge (collinear lines, arcs on one circle)
key it by the fragment it starts with along its entity, `Own` when it is a
whole circle, and by the smallest of those keys when it spans several
entities. So a cut inside the edge (merged halves, a line ending on it)
never renames it or the names built from it.

- Saved format: `CurveFragmentKey` changes shape, so `RegionRef`, `RegionKey`
  and every tag holding fragment keys change.
- User sees: adding a crossing line splits only the fragment it crosses. The
  side faces of the other fragments of that entity keep their names (today
  every later fragment shifts its index and its picks move or break). A line
  splitting an outline edge of an extruded region keeps every name of the
  body, a fillet on the corner next to the split included.
- Branch: `feat/naming-format`.

## 8. Fingerprint v2

```rust
pub struct Fingerprint {
    pub centroid: [f64; 3],
    pub size: f64,
    pub geometry: GeometryKey,
}
pub enum GeometryKey {
    Plane { normal: [f64; 3] },
    Cylinder { axis: [f64; 3], radius: f64 },
    Cone { axis: [f64; 3], half_angle: f64 },
    Sphere { radius: f64 },
    Torus { axis: [f64; 3], major: f64, minor: f64 },
    OtherSurface,
    Line { direction: [f64; 3] },
    Circle { axis: [f64; 3], radius: f64 },
    OtherCurve,
    Point,
}
```

Repair by fingerprint accepts a candidate only with the same `GeometryKey`
variant, normal or axis within 10 degrees (a plane's normal with its sign,
its axis turned by the face's orientation, axes and lines without), radius within 10%, and a score (centroid
distance over the subshape's own scale, square root of the area or the
length, plus relative size change) under a threshold. The best must beat the
second best by a margin, otherwise the reference is ambiguous and the step
errors. The numbers are starting values the tests settle. occara gains the
surface and curve type queries it lacks. The order used for sorting stays
centroid, then size.

- Saved format: every `TopoRef` stores the new `Fingerprint`.
- User sees: fewer silent jumps to a wrong face of similar size nearby, and
  repair that works the same on small and large parts (today's 0.1 absolute
  tolerance is wrong at both ends).
- Branch: `feat/naming-format`.

## 9. No positional `side`

`FilletBoundaryEdge { side }`, `ChamferBoundaryEdge { side }` and
`HoleRim { center, side }` go. Their `side` is the edge's position in
fingerprint order on the created face, which changes when the geometry
does. The fallback names these edges as `EdgeBetween` of the created face
and its neighbor, which is the same identity without a position.

- Saved format: three tags removed.
- User sees: a pick on a fillet's boundary edge stays on the same edge when
  a dimension change reorders the edges.
- Branch: `feat/naming-format`.

## 10. Adjacency at every pick site, repair by neighbors first

One constructor builds every stored reference:
`NameRegistry::reference(&self, sub, model) -> Option<TopoRef>` fills the
name, the fingerprint and `adjacency`: the sorted names of the faces that
touch the subshape (share a vertex), itself excluded. `PickableFace` and
`PickableEdge` carry the adjacency from `rich_mesh`, and
`SelectedPick::reference` builds the stored reference on the pick side,
so no site stores `adjacency: vec![]`. Inserted parts store
the source document's names, like the name itself.

When the name resolves to nothing, `resolve_all` repairs in this order,
but only while the step that made the name is part of the walk: a name of
a suppressed or deleted step is lost (`NameRegistry::repair_only`).
1. Candidates of the same kind and `GeometryKey` variant, facing the same
   way (plane normals within the repair angle, axes parallel), scored by how
   many stored neighbors touch them. Keep the top score if it is more than
   half the stored neighbors, so the two caps alone never pick a side face.
2. One candidate left: accept it without a distance limit, the neighbors
   confirm it even after a large move.
3. Several left, or no adjacency stored: fingerprint v2 among them, with the
   margin.

`dependencies.rs` stops counting adjacency steps: the neighbors are a repair
hint, and counting them would block reordering and deleting the steps next
to every pick.

- Saved format: none (the field exists, it now holds data).
- User sees: picks survive edits that move or resize the picked face, as
  long as its neighbors are still there.
- Branch: `feat/naming-repair`.

## 11. Trim keeps the id and the constraints

New `SketchChange::SetEntity { id, entity }` replaces an entity's definition
and keeps its id and constraints. Trim gives the line's id to the piece that
still starts at the line's start point (or, when that part is trimmed away,
to the piece ending at its end point) through `SetEntity`. The other pieces
are new lines as today. Direction and incidence constraints on the line stay
with the kept piece, `Midpoint` and `EqualLength` are deleted. An endpoint
no curve uses anymore hands its constraints to the point it was coincident
with, else is deleted with them, and a notice names the user constraints
and dimensions deleted.

Decision, the start piece and not the longest: its fragments keep their
`Own` and `Cut` keys, so the side faces built from them keep their names.
`feat/trim-curves` (phase 5) reuses `SetEntity` for arcs and circles.

- Saved format: one new `SketchChange` variant.
- User sees: trimming an overhang keeps the line's horizontal, parallel and
  other constraints and the faces and picks built on it. No loose endpoints
  left behind.
- Branch: `feat/naming-repair`.

## 12. Region split keeps both halves (decided)

When the exact key is gone, `Profile::covered_by` starts from the region
holding the probe when it keeps at least half of the stored boundary
fragments (else the region keeping the most of them, at least half) and adds
neighboring regions across fragments of entities that did not bound the picked region, never across one that did. When a stored
wall bounds none of them, the start region absorbed a neighbor and is chosen
alone. All of them are chosen, `merge_regions` unions them, and the cap keeps the stored key
(section 6), so the body does not change. The stored reference stays as it
is until the user re-picks. The step warns that the pick changed and the shape may be wrong,
unless it found one region with the stored outline: the same curves, cut at
more points, with pieces whose key names another curve crossing where they
start, or a full circle cut at one point standing for itself uncut, as where a
line touches the region or is drawn from a crossing on it. A piece also stands
for the pieces of other curves lying on it, as a projected edge does for the
line drawn on it. Two lines lying on each other differ in their last bits, so
rounding decides whether they also cross somewhere on the way. Such a cut may
come, go and renumber the other cuts by that line without a warning.
A stored circle whose pieces in the key are each uncut or start at a cut by a curve with an id
above those of all other curves of the region bounded the region whole, since
a key names the curve with the smallest id cutting where it starts. Its stored
pieces then also match when the circle still has pieces and every one of them
bounds the found region, as where the touching line is deleted, two lines
touch the circle or a chord is drawn inside a hole. Where a curve with a lower
id named a piece, it still warns. Looks right on
that warning stores the regions it covers now beside the
reference (`RegionRef::accepted`, empty in older saves), which ends the
warning until they change and renames nothing.

That start is the rule for picks saved before `RegionRef::must_keep_half`. A
new pick is found by the sides of its walls (`profile/region_walls.rs`). A side
is the regions joined across curves that did not bound the pick, never across
one that did, nor two regions sharing a piece of one, since those lie on its two
sides. Joining must not put more new curves around them, which would mean the
search left the pick through a gap in its walls, as past the arc of a fillet.
When a stored wall bounds none of them any more, only regions with a stored
piece join. The side keeping the most walls is the pick, and it has to keep at
least half. Both sides of a wall keep it, so between equals it is the side with
the fewest new curves around it when that holds the picked point or all walls
still stand, or else the only one that stored curves enclose completely. A
moved pick is so found where it went. Without such a side the pick is lost: the
step fails with "A picked region is no longer in its sketch. Pick the regions
again." instead of taking the region its probe happens to lie in. The count is
of stored walls that have a fragment standing for them. Stored pieces along
lines lying on each other are one wall there, since rounding decides how often
such lines cut each other. A fragment stands for a wall as in the stored outline
above, by another curve lying on it or crossing where it starts, and one region
with the stored outline is found without the half. A circle the pick held whole
counts once the regions hold all of its pieces.
Copies the pattern no longer makes are left out of that count, and so are the
pieces of other curves that start where such a copy cut them, so a plate around
six slots or with eight notches in its edge keeps its pick when their count
drops. The curves left must enclose the regions at the probe alone, so a pad
around a hole, whose outer square was such a copy, is lost and does not become
the plate. A deleted curve or pattern still counts against the pick.

Before all that, a new pick is looked for beside trims
(`profile/trim_gaps.rs`). A trim in the middle of a curve moves its rest onto a
new curve (section 11), so a wall there gets another id and the cuts are
counted anew. Nothing saved says which curve it was cut from, but the sketch
shows it: the new curve comes later in it, runs on along the same line or
circle in the same direction, and starts behind a gap, or touches when the old
one was extended back. While no region has the outline of the pick, the walls
of the sketch as it is are named as if the gaps in the curves of the pick were
closed. The regions with all its walls under those names are the pick, without
a warning when it is one with the stored outline, so a chamfered corner still
warns. All gaps are closed first, then only the newest ones, eight sets at
most (`CLOSED_PER_PICK`). Of older curves that end at the same place the one
the pick names was trimmed, else the oldest. So a trim neither loses nor moves
a pick whose region it leaves as it was, and one it changed goes by the rule
above. Not found this way is a pick whose old curve is deleted after the trim,
or no longer in line with the new one. `tests/trim_picks.rs` of
`modeling-module` trims every curve of a few layouts in the middle.

The stored pick does not say on which side of a wall it lay. So a washer
standing alone whose rim is deleted builds its hole, with the warning, and one
whose rim is drawn again is lost, since the ring and the hole keep the same
wall. `tests/data/region_edits.txt` of `modeling-module` lists what ordinary
edits do to new and saved picks.
A pick saved before `RegionRef::must_keep_half` counts its fragments by their
exact keys and still takes the region at its probe, so the step builds wrong
but warns. The dialog seeds each stored reference as the
regions it covers, so both halves show selected and clicking one keeps the
other as its own reference.

- Saved format: `RegionRef::must_keep_half`, set on every new pick, false when
  absent (`saved-format.md` section 11).
- User sees: a line drawn across an extruded region no longer shrinks the
  body to one half. `tests/regions.rs`
  `region_reference_survives_added_intersection` changes to assert the full
  region.
- Branch: `feat/naming-repair`.

`feat/naming-repair` also fixes three region bugs on the way: the probe is
the scanline midpoint farthest from the boundary, circle pieces are keyed by
the order along the cutter (two full circles by the side of the line through
both centers) instead of where angle 0 lies, and tangent touches within the
point tolerance close regions, curves splitting at endpoints of other curves
lying on them.

## 13. Twins: no two subshapes a step makes share a name

A rule can give several subshapes one name: the two walls and rims of a
ring (edges were matched to their fragment by centroid only, which
concentric circles share), the two spine edges of a lens (two arcs meet at
both its corners), the two lateral faces of a lofted lens (each touches
both ends of either arc). Such names resolve to two subshapes, the
reference falls to its fingerprint, and a thin wall (0.8 mm at r 25.5) is too
alike to tell apart, so a Chamfer or a Project on it fails and a click
selects both.

- Each region edge carries the key of its fragment, matched by centroid and
  length (`BoundaryEdge::key`), and the key the centroid alone gives
  (`shared`). Where several edges have one `shared` key, every name built
  from it becomes `NameTag::Twin { index }` with that shared name as its
  parent, `index` ordered by the true keys. Spines sharing a pair of
  fragments order by the true pair, then by which end of the first
  fragment's edge they sit at. Lofted faces order by the fragment they run
  along, then by their centroids, since a loft into a circle splits a lens
  arc in two. A name no other subshape held stays as it was.
- A stored name that no longer resolves finds the subshapes whose names hold
  it as a twin parent (`NameRegistry::twins_of`, `TopoName::untwins_to`),
  and chooses among them as it did when they shared it: neighbors, then the
  fingerprint. So it resolves to the subshape it meant or fails as it did,
  never to another one. No migration: the stored names stay valid as the
  twins' parents.
- Names numbered among subshapes with equal parents (`EdgeBetween`,
  `VertexOf`, `FaceAmong`, the extrude side and edge indices) count the
  twins of one shared name as that name (`TopoName::untwined`), and twins
  number their split pieces by the solids of all of them. So the indices
  stay as before and every name a step gave before twins untwins to exactly
  the subshape it named. Body ids and part numbers take the untwined face
  names and stay too.
- Names that held several subshapes without a number before twins (a
  fillet face along twin edges, pieces of twins split on one solid) still
  untwin to all of them and choose by neighbors, then the fingerprint, as
  before.
- Pieces a later boolean splits a face or edge into still share its name.
  A pick stands for the piece nearest its fingerprint
  (`ModelingViewportState::pick_is`), so a click selects and highlights one
  piece and a click on the other adds it.

- Saved format: one new `NameTag` variant, written only for twins.
- User sees: Chamfer, Fillet and Project on either wall of a thin ring, and
  one click selecting one of two edges that once shared a name.
- Tests: `tests/unique_names.rs`, `tests/user_test_projects.rs` (no step
  of the baseline projects of 2026-11-30 names two subshapes alike, and
  `crates/cadara/tests/baselines.rs` checks they build as that build did),
  `tests/old_names.rs` (every face, edge and vertex reference and body id
  the build before twins took resolves as it did, to the same subshape and
  body or to none, and its name still holds that subshape), and
  in `modeling-workspace` `tests/twin_selection.rs` (each such reference
  highlights only its subshape).

## 14. Extrude ends on a curved face

To next, and To face on a curved End face, extrude a long prism and cut it
at the target, keeping the pieces that start at the profile, and for a
cut To next from outside the body the pieces of the body's first stretch
those touch. The prism's
caps, side faces and spines are named as for Distance. Faces of the result
that are new and not the start cap become the end cap
(`ExtrudeCap { region, side: End }`, `FaceExtrudeCap { End }`). An edge
where a side face meets the target takes the side face's end edge name
(`ExtrudeCapEdge { boundary, End }`, `FaceExtrudeCapEdge { End, index }`).
Several faces or edges under one name become twins (section 13). A flat
target gives the names and volume of a Distance extrude to it.

- Saved format: none.
- User sees: the end of such an extrude and its rim edges are named like
  the end of a Distance extrude, so picks on them work the same.
- Tests: `tests/extrude_up_to_surface.rs`.

## Branches and order

`feat/naming-edges` (1 to 5), then `feat/naming-format` (6 to 9, needs
`EdgeBetween` from edges for 9), then `feat/naming-repair` (10 to 12, its
repair needs fingerprint v2). Sequential, all in `modeling-module` plus
occara for unify and the geometry queries. `feat/naming-repair` also touches
the pick sites in `cadara` and `modeling-workspace`: one constructor call
per site, rebased onto whatever phase 3 has landed (`refactor/doc-state`).
`feat/naming-edges` changes the extrude walk that `feat/preview-diff` also
edits, whichever lands second rebases.

## Tests

`feat/naming-edges`, in a new `tests/pickable_names.rs` with one shared
check (every face, edge and vertex has a name, `rich_mesh` reports 0
unnamed):
- Pickable names after fillet, chamfer, linear pattern of a cut, body mirror,
  shell, sweep, loft, through-all cut and two-sided extrude (the plan's
  list), plus full revolve.
- After a fillet, the untouched far spine edge still resolves by its
  `ExtrudeSpineEdge` name (the history fix, which the fallback alone would
  not catch).
- Two-sided extrude has 6 faces and 12 edges, all with extrude names.
- Face extrude of a whole top face has 6 faces and an old side face name
  resolves to the merged side.

`feat/naming-format`:
- Outline edit under a face sketch: a notch in the base sketch, the sketch
  on the cap still resolves with no error.
- A crossing line added before an existing crossing: a pick on the side
  face of a later fragment of that line still resolves to the same face.
- Fingerprint repair refuses an ambiguous candidate (two mirrored equal
  faces) and a different surface kind at the same place.
- A fillet boundary edge pick stays on the edge along the same neighbor
  after a dimension change that reorders the created face's edges.

`feat/naming-repair`:
- Trim: the kept piece has the line's id and its horizontal constraint, and
  a side face pick on it still resolves.
- Split pieces plus a dimension change: a line splits a picked region, both
  halves are extruded (full mass), and still after a dimension moves the
  line.
- Repair by neighbors: a face pick whose name died and whose face moved
  beyond the fingerprint tolerance resolves through its neighbors.
- Picks from `rich_mesh` carry their neighbor names, and a step's
  dependencies leave out the adjacency steps.

## Saved format work (`feat/format-version`)

- No version bump: format and module versions stay `1` until 0.1. Files saved
  before `feat/naming-format` stop opening, with a parse error rather than
  the "newer CADara" message. Fine before 0.1, test
  projects go with it, `draft.recovery` too.
- After 0.1 the naming rules are part of what stored args mean: a stored
  `TopoRef` only resolves right under the rules that produced it. Any later
  change to tags, fallback order or fragment keys then needs a
  `Module::version()` bump and a migration that rewrites stored names, which
  needs a rebuild per step. So all three naming branches land before 0.1.

## Decisions

1. A closed curve drawn later fully inside a picked region (a circle in an
   extruded plate) keeps both pieces, like a split, so no hole appears until
   the user re-picks (`feat/naming-repair`).
2. A pick repaired through its neighbors shows a light warning in the step
   status ("a pick was repaired, check it"), as a step warning through the
   existing warnings path (`feat/naming-repair`). Looks right beside it
   stores the repaired subshape's current reference as one undo step, which
   clears the warning (`fix/phase2-feedback`).
3. `SplitPiece { index }` orders the pieces of a split name by their names,
   not by size, so a dimension change that swaps sizes keeps the names on
   their bodies (`feat/naming-format`). Rule: compare the pieces by the
   timeline positions of the names on their faces (the step that
   registered each name, then its order within that step, which follows
   the sketch's entity creation order), oldest first.
   The first piece keeps the names and the body identity.
