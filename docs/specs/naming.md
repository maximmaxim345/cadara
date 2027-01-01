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
joint `EdgeEnd { end }` as a vertex reference, hiding cylinder seams.

## Finding: why edges went unnamed

Measured before this spec, at `b4cd0aa3`, with a throwaway test that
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

No vertex was named in any model (only Import named vertices). Unnamed edges
drew but were not pickable, so nothing on a loft or sweep could be filleted.

## Names

```rust
pub enum NameTag {
    // unchanged: ExtrudeCap, ExtrudeSide, ExtrudeCapEdge, ExtrudeSpineEdge,
    // FaceExtrude*, FilletFace, ChamferFace, HoleWall, ShellInnerFace,
    // SweepSide, LoftSide, PatternInstance, Imported, Inserted, SplitPiece
    // added with their steps: HoleFloor (hole.md), CombineTool (combine.md),
    // Coil* (coil.md), Rib* (rib.md), Thicken* (thicken.md), Lid (lid.md),
    // Contour* (contour-flange.md), Flange* (flange.md),
    // SheetRip (convert-to-sheet.md), Gear*, Thread (thread.md)
    // below: Twin (section 13), LoftTip (17), SplitOff and SplitCut (20)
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

## 3. Pattern copy edges and vertices

`instance_names` names the edges and vertices of each copy like its
faces: `PatternInstance { index }`, kind `Edge` or `Vertex`, parent the source
subshape's name. Copies of whole bodies are named the same way. Copies of
unnamed delta subshapes fall to the pass.

- Saved format: none (the tag exists).
- User sees: copy edges named after their source, so a fillet on a copy
  survives edits like one on the source.

## 4. Unify same domain after booleans

After every boolean whose result becomes the body (`fuse_into_body`,
`subtract_from_body`, the hole cut), run OCCT's
`ShapeUpgrade_UnifySameDomain` (faces and edges, no B-spline concatenation)
on the solids the boolean produced, never on other bodies, and remap names through its history. occara gains the call with its history,
never throwing.

OCCT's merge writes into the edges it gets and, where it can't build a
merged face, leaves what it wrote on the faces it keeps. The result shares
those edges with the body before the step, so the merge runs on a copy, and
the body takes only the merged faces and edges from it, each merged face on
a surface of its own. Every other face, edge and vertex stays the one the
boolean made. The merged body has to pass the checks of a boolean's body
(`docs/specs/steps.md`), else the boolean's result stays unmerged, and its
edges get back the tolerances and curves they had before the merge. The
kernel's checks refuse some merged round bodies that are fine and whose
merged faces and edges saved picks name. When they refuse the merged body
and pass the unmerged one, the merged one still stands if both hold the same
volume, the unmerged one passes the checks of a boolean's body too and every
merged face draws whole. A Combine's merged body also has to draw its merged
faces whole when the kernel's checks pass it, and to keep the volume within
0.1 %. A Join or Cut whose merged body doesn't keep it measures what its bodies
share, since the unmerged body can be the broken one, and the merged one stands
when it holds the volume that leaves.

When two named faces merge, the merged face carries both names. `name_of`
returns the older one (registration order), so new picks store the older
name and old picks of either name still resolve. Seam edges between them are
deleted with their names.

- Saved format: none.
- User sees: extruding a whole top face gives 6 faces, not 10, and no seam
  ring to pick or to fail a fillet on.

A boolean compares its arguments with each other, not the solids inside one
argument, so bodies that touch keep the faces they meet by inside the solid
an Add joins them into. Where one of them is a New body with `owns_faces`
(section 15), `without_seams` makes that solid again from each body apart,
and those faces go.

## 5. Two-sided and symmetric extrudes as one prism

The region face is moved by `-start` along the normal (a transform whose
history maps the region's boundary edges onto the moved face) and extruded
once by `start + end`. Same for face extrudes. Caps keep their names (Start
at the back, End at the front), side faces and spine edges come out whole.

- Saved format: none.
- User sees: no ring of edges around the middle, one side face per profile
  edge, fillets along the full height work.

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
A round profile has no plane, so its start is picked by what the path's
ends are (`EndRank` in `walk/sweep_path.rs`, sweep-loft.md).

- Saved format: same type, different meaning (no compatibility needed).
- User sees: a notch or any outline edit in the base sketch no longer renames
  the cap, so a sketch on the cap and picks on it keep working.

## 7. Fragment keys by the cut they start at

`CurveFragmentKey { entity, start }` replaces the running `fragment` index.
`Own` is the fragment starting at the entity's own start point (lines, arcs,
an uncut full circle). `Cut { by, nth }` starts where entity `by` crosses it,
the `nth` crossing by `by` counted from the entity's start. Several entities
crossing at one point: `by` is the smallest id. A cut full circle has only
`Cut` fragments, and so has a cut closed spline. Where both curves are closed
neither has a start to count from. Two circles go by the side of the line
through their centers. A closed spline or a whole ellipse and another closed
curve that cross twice go by the way: `nth` is `1 << 30` where the cut curve
runs into the other and one more where it runs out, numbers no count reaches. So
when one of the two is trimmed or closed later, its cuts get new names and none
is passed on. For more crossings, and where one of the two crosses itself and so
has no fixed inside, `nth` holds a hash and the count along that curve, with the
highest bit set. The hash is of the spline points the crossings lie behind, or
of the quarters of the ellipse (from its axis end, for a projected one from
where the model's edge starts), and of the way in or out at each, left out where
the other curve crosses itself. So a name stays while the crossings keep to
their gaps, and is gone once a point added, deleted or passed or a turned
ellipse changes that. The repair then finds the piece by place.

A name of more than two crossings goes to another piece in two rare cases. One
is a change that takes every crossing past so many points that the same list
comes out, at least two crossings on, as when an oval across a spline of four
points makes half a turn. Where a spline crosses itself one crossing on is
enough. The other is chance: 20 bits of the hash are kept, so a changed list
gets the old number about once in a million edits.

Sketch pattern families map `by` through the pattern like
`entity` (a copy's cut by a copied entity maps to the source's cut).
Fragments a region joins into one edge (collinear lines, arcs on one circle)
key it by the fragment it starts with along its entity, `Own` when it is a
whole circle, and by the smallest of those keys when it spans several
entities. So a cut inside the edge (merged halves, a line ending on it)
never renames it or the names built from it.

- Saved format: `CurveFragmentKey` changes shape, so `RegionRef`, `RegionKey`
  and every tag holding fragment keys change.
- User sees: adding a crossing line splits only the fragment it crosses. The
  side faces of the other fragments of that entity keep their names (before,
  every later fragment shifted its index and its picks moved or broke). A line
  splitting an outline edge of an extruded region keeps every name of the
  body, a fillet on the corner next to the split included.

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
    /// What the kernel can't measure, never repaired by fingerprint.
    Unknown,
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
  repair that works the same on small and large parts (the 0.1 absolute
  tolerance before was wrong at both ends).

## 9. No positional `side`

`FilletBoundaryEdge { side }`, `ChamferBoundaryEdge { side }` and
`HoleRim { center, side }` go. Their `side` is the edge's position in
fingerprint order on the created face, which changes when the geometry
does. The fallback names these edges as `EdgeBetween` of the created face
and its neighbor, which is the same identity without a position.

- Saved format: three tags removed.
- User sees: a pick on a fillet's boundary edge stays on the same edge when
  a dimension change reorders the edges.

## 10. Adjacency at every pick site, repair by neighbors first

One constructor builds every stored reference:
`NameRegistry::reference(&self, sub, model) -> Option<TopoRef>` fills the
name, the fingerprint and `adjacency`: the sorted names of the faces that
touch the subshape (share a vertex), itself excluded. `PickableFace` and
`PickableEdge` carry the adjacency from `rich_mesh`, and
`SelectedPick::reference` builds the stored reference on the pick side,
so no site stores `adjacency: vec![]`. Inserted parts store
the source document's names, like the name itself.

A new pick also stores where it lay (`RefSelector::Near`, `topo/place.rs`):
the box around it and how the two faces beside an edge leave it, or
whether a cylinder face is a boss or the wall of a hole. An arc and a part
of a cylinder also store the way from their axis to their centroid, any
other curved face its normal at its middle (`Place::bulge`). The Part
workspace adds this place to every pick a step did not hold before
(`ModelingOperation::place_new_picks`), and Looks right to every face, edge
or corner it stores (`Neighbors::placed_reference`). A pick saved without
one, and every snap of a joint, has `RefSelector::Single`.

When the name resolves to nothing, `resolve_all` repairs the pick, but only
while the step that made the name is part of the walk: a name of a
suppressed or deleted step is lost (`NameRegistry::repair_only`), and so is one
of a body a damaged file left out (`NameRegistry::note_damaged`,
`attachments-and-step-import.md`).

A pick with a place only takes what is plausible there. A candidate has to
face alike, lie between faces that leave it alike (within the repair angle),
and be near: across from the picked piece, its middle no farther away than
that piece's box is long, a corner within half its shortest edge, a whole
circle or cylinder with its middle inside the old one's box.
1. Everything lying on the picked line, circle, plane or cylinder with one
   middle inside the other is a piece of it, and the pick stands for all
   pieces: an edge a notch cut in two is both halves. Of faces, only those
   beside a stored neighbor when some are, so a pillar in the gap of a
   picked ring is no piece of it.
2. After a resize the picked side lies elsewhere than its stored place, which
   a build never changes. The candidates the same step made that lie on one
   line or surface, all of its pieces together, and bulge the way the pick
   did, within the repair angle, take over when they touch
   every stored neighbor still in the model and more of them than the pieces
   of 1. Only the redrawn face itself may be gone from the neighbors of an
   edge or corner, and more than half of them must be left. So the next
   riser of a stair, the other wall of a channel and the hole beside a lost
   one never stand in for it, nor the other end of a slot or the back of a
   plate whose front and back are arcs.
   A whole circle has two neighbors only, as a rim has a cap and its wall,
   so half is enough for one when the line found lies around the old axis
   (`Place::whole_circle`, false in older saves). A round rim resized and
   then cut into arcs so keeps its fillet, with the warning. A corner
   rounded elsewhere on that face, the rim of the hole in it and the other
   end of the wall never stand in for it.
3. Otherwise the pick is lost, also when a resized side was drawn again so
   that it no longer reaches both of its neighbors, or a resized arc in
   pieces, each of which bulges another way, or a rim whose wall leaned more
   than the repair angle when it was picked. No position alone decides.

Two shapes look alike to this rule. A side cut back at both corners keeps
its middle, which lies where the pick lay, so the pieces of 2 only take over
from pieces on the old place when they do not lie behind it. A side moved
back and then drawn with a boss that reaches exactly to its old place is
taken for that, and a side drawn forward at both corners for a moved one
with a notch.

A field that takes one plane, line or edge reads the nearest piece
(`NameRegistry::resolve_nearest`), of equally near ones the first in the
order of `sort_by_fingerprint`. Its warning says "A picked edge was cut and
its nearest piece is used, check it." (or "face"), and Looks right stores
that piece. So a Split still cuts along the whole plane of its face, a Gear
stands on the middle of that piece, or keeps the center of its round edge, a
Lid lies on that piece of the rim and Convert to sheet reads its walls from
it. When the piece doesn't do for the step, its error says why. Fillet,
Chamfer, Shell, Extrude on faces, Draft, Delete face, Thicken, Flange and the
edges of Convert to sheet take every piece. Offset face takes the pieces the
name resolves to and warns about pieces left out (section 13). A joint snap
takes one piece of each pick, the first of its edge, face and corner that touch
each other, and is lost when none do (`joint-alignment.md` section 1).
Two picks lying on one edge, the halves of a side drawn whole again, are
both found.

A Hole numbers its walls by the order of its centers. If a picked wall
changes and exactly one wall at another center of that Hole still matches
the pick, in the same section of the hole, the step keeps the wall its
number names and warns. Pick again chooses the intended wall. Looks right
stores the wall the step used. Moving a center alone gives no warning.

A circle that is only read for its center or axis outlives its rounding. The
face of a fillet or chamfer has the edge it took as its one parent, so when
the name of a picked circle is gone and such a face names it, the circle
between that face and the flat face the pick stored as its neighbor stands
in (`NameRegistry::rounded_rim`). It has the center and the plane of the old
one, so nothing warns and the pick is left as it is stored: without the
fillet it finds its own circle again. Joint snaps on a circle and on the end
of a cylinder read it, and the axis of a Revolve, a Pattern, a Coil and a
Datum, and a Datum on the center of a circle. A fillet, a chamfer or a projection of the circle
itself does not, nor does a pick stored without a place. A circle whose
rounding was rounded again on the flat face, or cut off there, is lost, only
the end of a cylinder then goes to where its wall ends (`joint-snaps.md`,
What is stored).

In an assembly a name also says which instance it lies on, nested ones
included. A pick there is only repaired on its own instance, never on
another part at the same place.

The build keeps what it found for a pick until the names change, and looks
the faces at an edge up in one index (`Repairs` in `topo/registry.rs`).

A pick without a place (`RefSelector::Single`) is repaired as before places
were stored, however far away the candidate is:
1. Candidates of the same kind and `GeometryKey` variant, facing the same
   way (plane normals within the repair angle, axes parallel), scored by how
   many stored neighbors touch them. Keep the top score if it is more than
   half the stored neighbors, so the two caps alone never pick a side face.
2. One candidate left: accept it without a distance limit, the neighbors
   confirm it even after a large move.
3. Several left, or no adjacency stored: fingerprint v2 among them, with the
   margin.

A name can also still be there but on another subshape. A cut names the
pieces it leaves on several bodies by the order of their oldest faces, and
twins (section 13) are numbered by their keys, so both may trade names when a
curve is drawn again. When what the name leads to does not have the stored
fingerprint and there are other pieces or twins of the same name, the walk
looks among them (`NameRegistry::other_piece`):
1. The only one with the stored fingerprint is what was picked. The named one
   stays, with the warning, when it still touches every stored neighbor and
   the one with the fingerprint does not: a resize put that one there.
2. Else, when the size changed too, the one that touches every stored
   neighbor the named one touches and more of the others than any other
   piece. When several touch as many, the named one stays, with the warning.
   It also stays with the warning when a stored neighbor is gone and another
   piece touches as many of the rest, since the gone one may have told them
   apart, but not when it is clearly the nearest to the stored fingerprint. A
   neighbor a fillet separates from the named one says nothing.
3. Else the named one stays, without a warning: a resized part keeps its
   names.
The step warns and offers Looks right as for a repair, and an open dialog
highlights the subshape the pick leads to.

So a resize alone can move a right pick, always with the warning. A tube has
an outer and an inner wall that touch the same two caps, so only their
position tells them apart. When the tube is resized so that its inner wall
gets the radius the outer one had, a pick on the outer wall goes to the inner
one. An edge of the outer rim stays, since the two rims run in opposite
directions.

`dependencies.rs` stops counting adjacency steps: the neighbors are a repair
hint, and counting them would block reordering and deleting the steps next
to every pick.

- Saved format: the variant `RefSelector::Near` (modeling version 46).
- User sees: picks survive edits that move or resize the picked face, and
  one drawn again as long as its neighbors are still there. A pick never
  moves to another side of the part: the step says it is lost. A pick on one half of a cut body, or
  on one wall of a tube, stays there when a line or a circle is drawn again.
- Not covered: the plane of a Section put on a face, which stores the name
  alone.
- Tests: `tests/other_half_picks.rs`, and `tests/twin_selection.rs` in
  `modeling-workspace`.

## 11. Trim keeps the id and the constraints

New `SketchChange::SetEntity { id, entity }` replaces an entity's definition
and keeps its id and constraints. Trim gives the line's id to the piece that
still starts at the line's start point (or, when that part is trimmed away,
to the piece ending at its end point) through `SetEntity`. The other pieces
are new lines. Direction and incidence constraints on the line stay
with the kept piece, `Midpoint` and `EqualLength` are deleted. An endpoint
no curve uses anymore hands its constraints to the point it was coincident
with, else is deleted with them, and a notice names the user constraints
and dimensions deleted.

Decision, the start piece and not the longest: its fragments keep their
`Own` and `Cut` keys, so the side faces built from them keep their names.
Trimming arcs and circles uses `SetEntity` too.

A trimmed circle becomes an arc and a trimmed ellipse an elliptical arc. What
follows holds for both. A curve numbers its cuts by an arc along
that arc, and those by a full circle as section 12 says, so the pieces of
the curves crossing the circle could swap names, and a body built on one of
them could jump to a neighboring region. So the trim records which circle
the arc was (`SetFromCircle`, `Sketch::from_circles`), and so does a later
trim in the middle of that arc for the new arc it adds. Cuts by any arc of
the circle carry the circle's id, and a cut by or on such an arc has the
number it would have with the whole circle still there. So the numbers stay
through every further trim, through Extend and when an arc is deleted.

That holds for arcs that still lie on one circle, with center and radius
within the point tolerance. When a changed radius takes one off it, the arc
with the circle's id keeps the names, or the one recorded first once that
arc is deleted. Each other arc names its cuts by its own id and counts them
by itself, or with those on the same new circle by the id of the one
recorded first. When the radii are equal again, the names are the old ones.
Deleting an arc never passes its names on to one that had left its circle:
that one is then recorded with the id it goes by.

The piece at the start of the arc keeps the name of the curve cutting there
instead of `Own`. When a fillet or a chamfer takes that corner, the piece still
stands for the wall of a picked region that has this name.
A pattern copy of such an arc is an arc of the copy the
pattern makes of the circle, whether or not that circle is in the pattern.

What this does not keep:

- The pieces on the new arc of a trim in the middle have that arc's id, as
  those on a new line have.
- A curve that is moved off the circle where its missing part was has one
  cut less, so its other cuts by the circle can get lower numbers although
  nothing changes to see. A sketch fillet of a corner of the arc moves the
  other curve off the circle in the same way.
- A curve drawn later from the start of the arc names the piece there when
  its id is the smallest.

An arc trimmed by an older build has no record and keeps the names it got,
so saved projects build as before.

- Saved format: two new `SketchChange` variants, and a field of the sketch
  that is left out unless a circle was trimmed.
- User sees: trimming an overhang keeps the line's horizontal, parallel and
  other constraints and the faces and picks built on it. No loose endpoints
  left behind.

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
Where the cuts of a closed spline got new numbers (section 7) and no side
keeps half, the regions at the probe are the pick, with the warning, as long as
its curves and no others enclose them.

A sketch whose outline is deleted and drawn again keeps none of these walls,
so that alone lost every pick, and every step after it. That rule was made
so that a pick never slides onto a neighbor. Where there is no neighbor it only cost
the user the whole part for swapping a circle for a hexagon. So a pick whose
curves bounded every region of its sketch (`RegionRef::whole_sketch`, set
when it is picked) takes the region drawn instead when nothing of its
outline bounds or hangs open any more, the sketch has exactly one region
and that holds the picked point (`Profile::drawn_again`). A curve turned into
construction is no outline either, and curves and texts that close no drawn
region don't count. The step warns like for any region found again, and the
caps keep their names, so sketches and picks on them stay. Sides and edges
are named after the curves, so a Fillet of the old rim is lost, unless a
circle is drawn again around the same center: that rim is found by its
place or its neighbors (section 10), with a warning on the Fillet as well.
Looks right also stores the new outline as `RegionRef::boundary`. From then
on that finds the region and the key only names it (`RegionRef::sought`), so
the old circle coming back, as by an undo, doesn't take the step back to it.
With a second region, as a square within the hexagon, or an outline drawn
elsewhere or left open nothing says what was meant, and the pick is lost. So is one that had an
unpicked region around or beside it when it was picked, since the only
region left can be that one. Curves drawn after the pick look like a new
outline: when only the outer one of a plate with a later hole is deleted, the
step takes the disc of the hole, with the warning, until another outline is
drawn.

Before all that, a new pick is looked for beside trims
(`profile/trim_gaps.rs`). A trim in the middle of a curve moves its rest onto a
new curve (section 11), so a wall there gets another id and the cuts are
counted anew. Nothing saved says which curve it was cut from, but the sketch
shows it: the new curve comes later in it, runs on along the same line,
circle or ellipse in the same direction, and starts behind a gap, or touches when the old
one was extended back. While no region has the outline of the pick, the walls
of the sketch as it is are named as if the gaps in the curves of the pick were
closed. The regions with all its walls under those names are the pick, without
a warning when it is one with the stored outline, so a chamfered corner still
warns. All gaps are closed first, then only the newest ones, eight sets at
most (`CLOSED_PER_PICK`). Of older curves that end at the same place the one
the pick names was trimmed, else the oldest. So a trim neither loses nor moves
a pick whose region it leaves as it was, and one it changed goes by the rule
above. Not found this way is a pick whose old curve is deleted after the trim,
or no longer in line with the new one, and one beside a trim in the middle of a
spline, as nothing left shows how the spline ran there. `tests/trim_picks.rs` of
`modeling-module` trims every curve of a few layouts in the middle.

The stored pick does not say on which side of a wall it lay. So a washer whose
rim is deleted can build its hole, with the warning: standing alone, or on a
plate once a line crosses it. One whose rim is drawn again is lost, since the
ring and the hole keep the same wall. `tests/data/region_edits.txt` of
`modeling-module` lists what ordinary edits do to new and saved picks.
A pick saved before `RegionRef::must_keep_half` counts its fragments by their
exact keys and still takes the region at its probe, so the step builds wrong
but warns. The dialog seeds each stored reference as the
regions it covers, so both halves show selected and clicking one keeps the
other as its own reference.

- Saved format: `RegionRef::must_keep_half`, set on every new pick, false when
  absent (`saved-format.md` section 11).
- Saved format: `RegionRef::whole_sketch`, left out while false
  (`saved-format.md` section 11).
- Tests of an outline drawn again: `tests/redrawn_outlines.rs` in
  `modeling-module`, `tests/redrawn_outline.rs` in `cadara`.
- User sees: a line drawn across an extruded region no longer shrinks the
  body to one half. `tests/regions.rs`
  `region_reference_survives_added_intersection` changes to assert the full
  region.

Three more rules keep regions stable: the probe is the scanline midpoint
farthest from the boundary, circle pieces are keyed by the order along the
cutter (two full circles, or arcs trimmed from one, by the side of the line
through both centers) instead of where angle 0 lies, and tangent touches
within the point tolerance close regions, curves splitting at endpoints of
other curves lying on them.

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
  arc in two. Faces a Thicken grows from the pieces of one face order by their
  centroids. A name no other subshape held stays as it was.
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
  (`SelectedPick::stands_for`), so a click selects and highlights one
  piece and a click on the other adds it. A step that names what it makes after
  a picked edge has to tell the pieces apart itself. Flange and Convert to
  sheet do so with a stored number per pick (`flange.md`, Face names).

### Later twins

An Extrude of several picked faces makes one prism per face. The pieces a cut
left of one flat face on one body share its name, so their prisms got the
same names too, each in an entry of its own. A name led to the first entry
only: a step picked on the second cap worked on the first without a word, and
a click on either lit up both.

- The subshapes of the first of these prisms, in the order the faces are
  picked, keep their names. Those of each later one become twins with an
  `index` from `LATER_TWIN` (2^31) on, counted by the earlier prisms with that
  name (`tell_parts_apart`).
- A stored name that was shared leads where it did: to the first prism's
  subshape while that is there, else to the next one's
  (`NameRegistry::resolve_as_before`). The rules of section 10 then apply, so a
  pick saved on the second cap, whose step worked on the first cap so far,
  moves to the second one with the warning. Its step changes the shape of that
  saved part.
- Names later steps made from a shared name, like a fillet face along the edge
  of each cap, were one entry. They hold a later twin as a parent now and a
  stored one still chooses among all of them by neighbors, then by the
  fingerprint.
- Copies of both prisms made one body at a time (a Pattern of bodies) had
  entries of their own too, so `NameRegistry::merge` numbers them the same way.
- The registration positions, which order bodies and number split pieces, count
  a later twin as the entry of its own it was (`NameRegistry::positions`), and
  body ids take untwined names, so parts keep their ids and numbers.
- When one of the faces is unpicked, the prisms after it are numbered anew. A
  pick on one that is still there stays on it, found by its position or
  neighbors with the warning where its name now leads to another one or to none
  (`NameRegistry::renumbered_twin`).
- Not covered: a pick on the prism of the face that was unpicked. In an Extrude
  that adds to the body, its cap and the cap edges along the shared sides move to
  the prism that takes over the number, without a warning, since the neighbors
  took over their numbers too and it looks like a resize. A new body warns.
- Not covered: when the cut is removed and the halves are one face again, the
  Extrude makes one prism with the plain names. A pick on the second cap has lost
  its name then, and when the joined cap is too different in size its step fails
  and asks for a new pick.
- Not covered: when the first face is picked again after the others, the names
  trade places. And of two new bodies made this way, the second still gets a new
  part number when a later step changes it, since saved ids depend on that.

- Saved format: one new `NameTag` variant, written only for twins. A later twin
  is the same variant, so an older build reads it, and finds it by neighbors or
  position.
- User sees: Chamfer, Fillet and Project on either wall of a thin ring, and
  one click selecting one of two edges that once shared a name. A step picked
  on the end of either half extruded from a cut face works on that half.
- Tests: `tests/unique_names.rs`, `tests/user_test_projects.rs` (no step
  of the baseline projects of 2026-11-30 names two subshapes alike, and
  `crates/cadara/tests/baselines.rs` checks they build as that build did),
  `tests/old_names.rs` (every face, edge and vertex reference and body id
  the build before twins took resolves as it did, to the same subshape and
  body or to none, and its name still holds that subshape), and
  in `modeling-workspace` `tests/twin_selection.rs` (each such reference
  highlights only its subshape). For later twins `tests/split_face_names.rs`
  (parts and references saved by the build before them build and resolve as
  they did or move to the piece picked with the warning, a step on the second
  cap works there, and unpicking one of three faces keeps the picks on the
  others).

### What a step does with a split face

An earlier step can split a face that a step picked while it was whole. A
piece is one of the faces the split left: they share the name inside one
body, and `SplitPiece` names the ones on other bodies (`NameRegistry::pieces`,
which compares names without their `SplitPiece`). A step never drops a piece
without saying so. Shell and Extrude of faces follow these rules
(`walk/split_face.rs`):

- **The pick fits no single piece** (several pieces in one body, none much
  nearer to the pick than the others): the step takes all of them and warns
  "An earlier step split a picked face, so its 2 pieces are open. Check
  them.". It failed before.
- **The pick stands for one piece** (always when the split left several
  bodies): the step takes that piece, as before, and warns "An earlier step
  split a picked face, and its piece on Part 2 stays closed. Pick that piece
  to open it too.". The parts have the names the Parts panel shows. With one
  body it says "its other piece". Extrude says "are extruded" and "is left
  out".
- Looks right stores the pieces the step took as they are now, Pick again
  goes to the field, and picking the pieces left out ends the warning too.
- The warnings come once the step has built. A step that fails shows only
  its error.
- **A pick made on one piece doesn't warn.** A pick stores the names of the
  faces around it, and one made after the split holds the wall that parted
  the pieces. For each other piece the first of these that applies decides
  (`covers`):
  - The pick stores a face that now touches only the other piece: it was made
    on the whole face.
  - The pick stores a face of a step, other than the one that made the split
    face, that also made a face around the other piece: it was made after the
    split. A hole beside the split says nothing, as it touches one piece only.
    Where every such face touches both pieces, as a chamfer around the whole
    face or the wall of a round pocket does, the pick was made on the whole
    face when a step it stores no face of made faces around both.
  - The piece has a neighbor the pick doesn't store: whole face.
  - Nothing around changed (a round plate whose outline is edited): the
    stored size, nearer to all pieces than to one.
- In rare cases these are wrong. Two halves that touch one wall of a pocket
  warn once a later step cuts into both. A pattern with more copies than when
  the face was picked can hide a piece. Either way the shape is the one built
  before, and Looks right or picking the piece ends a warning.
- A face that joined the picked one later, as of a block set flush beside
  it, counts as a piece of it once a cut parts them again.
- An **End face** of an Extrude (`walk/end_face.rs`) that is flat gives the one
  plane all its pieces lie on, without a warning. On a curved one the
  extrude ends on the piece the pick stands for, as before. It would have
  ended on the first piece it meets had nothing split the face, so when it
  passes a nearer one it warns "An earlier step split the end face, and this
  passes its nearer piece and ends on the farther one. Pick the nearer piece
  to end there.". When the piece lies on the other side than the one it met
  before, it warns "An earlier step split the end face, so this now runs the
  other way. Pick the other piece to turn it back.". When it can't end on
  the picked piece, or the pick fits none best, both of which failed before,
  it ends on the pieces it meets first and warns "An earlier step split the
  end face, so this ends on its piece on Part 2. Check it.". It says "one of
  its pieces" when that part holds another piece too, and "2 of its pieces"
  when it ends on several.
- An Extrude of several faces gives one warning for its End face, which says
  "part of this" when only some of them pass a piece or turn round. Looks
  right stores the piece it ends on. It is offered only when every face or
  region ends on that one piece, since one pick can't store several.
- The **End face** of a Hole, which must be flat, gives the same plane without
  a warning. A pick that fits none best fails as if the face were gone when its
  pieces lie on different planes, as after a Move of one part.
- Saved format: none.
- Tests: `tests/shell_split_face.rs`, `tests/extrude_split_face.rs`,
  `tests/hole_split_face.rs`.

### Sheet metal steps

These steps name every face they make, and their edges get the fallback
names of section 2:

- Contour flange: `ContourLeg`, `ContourBend`, `ContourEnd` and
  `ContourFlank`, by the sketch curves they come from and no index
  (`contour-flange.md`, Face names).
- Flange: `FlangeLeg`, `FlangeBend`, `FlangeTip`, `FlangeFlank`,
  `FlangeBendFlank` and `FlangeRelief`, with the picked edge as their only
  parent (`flange.md`, Face names).
- Convert to sheet: `FlangeBend`, `FlangeFlank` and `FlangeRelief` for its
  bends, and `SheetRip` for the end of a wall at an edge, with both walls as
  parents, and at a blunt inward corner the wall past it as a third
  (`convert-to-sheet.md`, Face names).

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

The bore of a Hole with To face on a curved End face is cut the same way.
Its wall keeps `HoleWall` and its end takes `HoleFloor` (`hole.md`, Face
names), as twins when it ends on several faces.

- Saved format: none.
- User sees: the end of such an extrude and its rim edges are named like
  the end of a Distance extrude, so picks on them work the same.
- Tests: `tests/extrude_up_to_surface.rs` and, for the bore of a Hole,
  `tests/hole_to_curved_face.rs`.

## 15. A New body next to the body it was made from

A New body made from a face of another body, up to one, or from a sketch
region another body was made from holds the same kernel face, edges and
corners as that body. One subshape has one name, the older one, so the new
body had no name of its own there and the older body claimed it. With
`owns_faces` (`Extrude`, `Revolve`, `Loft`) `owned_parts` copies such a
solid, and the copy carries only the names its own step gives it:

- The face it was extruded from is `FaceExtrudeCap { Start }` with that
  face's name as its parent, its edges are `FaceExtrudeCapEdge { Start,
  index }` with the face and the neighbor face as parents.
- From a region, the caps and their edges are named as for every Extrude and
  Revolve (section 6), by the step that made them, and a Loft's caps by
  their sections.
- What stays unnamed takes a fallback name (section 2).

The older body keeps its shapes and names, and so do the picks on them.
Sweep and Coil build their own caps and share nothing.

- Saved format: `owns_faces` (`saved-format.md` section 11).
- User sees: a new body stays the same part after later steps, and the
  edges where the two bodies meet can be rounded on either.
- Tests: `tests/new_body_identity.rs`.

## 16. A body whose name is gone

A step, a part name, the eye of a part and an instance of one body store a
`BodyId`: the step that made the body, its seed (the smallest name among its
faces then) and an index among bodies with one seed. An extrude, a partial
revolve, an open sweep and a loft have caps, which sort first and carry the
stored region key (section 6), so drawing a curve of the profile again keeps
the id. A full revolve and a sweep around a closed path have no caps: a side
face names them, and drawing its curve again loses the id. Picking the
region again renames the caps and loses the id of the others.

When no body the step made has the seed face any more, `Origins::redrawn`
looks for the body made from the same region:

- A cap seed holds the outline its region had. The body with the cap of a
  region the step picks now fits when the two outlines share more than half
  the curves of each and no region left unpicked is that alike or shares as
  many curves with the old outline.
- A side seed holds one curve. The region the step stores with that curve in
  its picked outline fits when the curve is gone from it and the outline
  picked and the one drawn now share more than half the curves of each.
- A copy (`PatternInstance`) of such a body is found by its source's face
  the same way.

Outlines count the pieces crossing curves cut their curves into, like region
keys do.

It resolves only when exactly one body fits and no step since split it.
After a split the piece whose faces were named first keeps the body's id,
and a curve drawn again comes last in its sketch, so the id may be on
another piece than the one picked. A step above the split still finds the
whole body. So these stay an error with Pick again: a body a cut split, half
of the outline or more drawn again, a body whose region is gone while an
equal one stays, the region beside the one that was picked, and a full
revolve or closed sweep whose region was picked again after the curve that
named it was drawn again, since the project no longer holds which curves lay
around it. A body made from adjoining regions picked together mostly stays
an error too: only the outline of the first of them is compared with the
outline around all of them, and the two rarely share more than half of their
curves.

A Pattern, Mirror, Move, Combine, Split or Scale that finds its body this
way warns "A picked body was repaired from its profile, check it.", once per
field, with Pick again. Looks right stores the id the body has now. A part
keeps its name, number and eye, and an instance of one body keeps placing
it, without a warning, as after a reorder. A click in a field of bodies
stores the current ids of the ones that field holds, and leaves the other
field of a Combine to its own warning. A Pattern holding a body under its old
and its new id copies it once. A project saved with both had two copies in
the same place and now has one, so a later step that picked the second copy
fails and asks for its body again.

An id that is still there may be on another piece too. So a step stores with
each piece of a cut body it picks a mark of that piece (`Step::piece_marks`,
one `PieceMark` per body): faces that not every other piece holds, named as
before any cut, enough of them to tell it from each other piece, up to four
per piece where it has them, and the center of the piece. The marks are taken
from the model in view when the body is picked, for a Scale from the model
before it. The mark of a piece a Split made holds a cut face of that Split,
which only tells that the Split made it. A body that neither divided has
none. Among the pieces of the same body the walk looks in this order
(`Pieces::marked`):

1. The only piece holding all marked faces that are still there. The faces win
   over the center: when a hole is all that tells two pieces apart and it is
   moved to the other piece, the step follows the hole, with a warning.
2. When several pieces hold them all, the one of those at the marked center.
   When none does, the one at the marked center among those holding marked
   faces of the most steps. That is how a half is found whose only own face
   was drawn again.
3. The piece with the stored id.

What the user sees:

- It is the piece with the stored id: the step builds without a warning.
- It is another piece: the step takes that one and warns "A picked body was
  repaired from its faces, check it."
- No piece or several fit, for example because the only face telling two
  halves apart was drawn again and the part was resized too: the step takes
  the piece with the stored id and warns "A picked body may be another piece
  of a cut, check it."
- The cut or Split that made the piece no longer divides the body, since it
  is suppressed, deleted, fails or passes the body by: the step takes the
  body with the stored id, which holds more than the piece picked, builds as
  it did before this warning and says "A picked piece is no longer cut off
  from the rest of its body, check it." Looks right drops the mark. A cut
  after the step says nothing. A piece whose own id is gone with the Split
  fails its step instead, and a step without a mark does not warn.
- The step takes the piece with the stored id, and its mark does not speak
  against it: the step has no mark, since it was saved before modeling version
  26 or its body was whole when it was picked. Or all marked faces are there
  and several pieces hold them, none at the marked center, like the two equal
  pieces of a ring between two slots after a resize. Or no piece holds all of
  them, and the one with the stored id holds faces of more steps than any
  other, like a half whose boss was moved to the other half. It warns "A
  region of Revolve 1 changed, so a picked body may be the other half of a
  cut, check it." when a curve picked around a region of an Extrude, Revolve
  or Sweep is gone since, that region made the body or a cut through it, and
  the pieces may have traded their ids for that.

Two pieces of a body can't have traded ids when the first face name only one
of them holds is older than every side face of the changed region, like the
start cap of an extrude cut across its height, or when as many curves are new
as are gone and none of the new ones made a face only the piece named later
holds. Two pieces with the same face names always may have. Pieces cut from
two bodies by one step share the names of the faces the cut made, so they may
have traded ids too, unless a face older than the step with the changed region
tells them apart. A step whose piece can't have traded its id does not warn.

Each warning shows once per field, with Pick again and Looks right, and none
when the field holds every piece. Looks right stores the ids and the marks of
the pieces the step takes now, as one undo step. When two pieces traded their
ids and another field of the step holds the other one, like the Target and the
Tools of a Combine, that field is stored along with it, so each keeps its
piece. Picking the body again stores its mark as it is now, also when its id
stays the same. In a field taking several bodies, a click on a held piece
takes it out, but after Pick again the first click on one whose mark is old
keeps it and marks it as it is now. The region picked again does not end the
warning of a step with a mark, and ends that of one without. Two pieces with
the same faces are the exception: once the part is resized their centers match
no more and they count as unmarked, so picking the region again ends their
warning, and a piece picked after the redraw may warn.

Still without a warning: the name and the eye of a part and an instance of
one body, which hold no mark, and a step without a mark when the region was
picked again since, when the step that made the body or the cut swept all
regions of its sketch, or when it is a Loft or a Coil with a profile, whose
changed curves are not looked at. With a mark too when the region was picked
again and the other half got faces of more steps than the picked one kept. A
piece whose stored id is gone fails its step with Pick again, with a mark too.
Picked faces and edges are told apart by their position and neighbors
(section 10).

- Saved format: `Step::piece_marks` and `ModelingTransaction::MarkPieces`,
  modeling version 26 (`saved-format.md` section 2). A body whose id is gone
  is found without it, so for picks saved before too.
- User sees: a step that copies, moves, combines, splits or scales a body,
  and the body's name and eye, survive drawing a line of its profile again.
- Tests: `tests/redrawn_bodies.rs`, `tests/instances.rs` in
  `assembly-module` and `tests/redrawn_body_picks.rs` in `cadara`.

## 17. A loft to a point

A loft that starts or ends at a point (`sweep-loft.md`) has no cap there and
no section at whose corners its side faces could be found.

- The point is `LoftTip { side }`, kind `Vertex`, `Start` for the first
  section and `End` for the last one. A fallback `VertexOf` would change
  with every edge added to the profile.
- The side faces, and with them the edges between them, are named as in the
  same loft without the point, whatever corners the regions have. That loft
  is built for its names alone, and the kernel's history of the edges of the
  first region says which face is which. The sections count regions only, so
  a point added before or after the regions renames nothing.
- One case is left: where every region's edge under a side is cut, the side
  has no `LoftSide` name and is told by its neighbors. Such a side is
  renamed when a point is added to a loft joined to or cut from a body,
  since its neighbors there are other faces, and a step on it asks for a
  repair. That is 8 of the 10 sides between a rectangle and a hexagon.
- With one region a side is `LoftSide { section: 0, boundary }` after the
  fragment it grew from. Two fragments with the same two ends (a half disc)
  make twins, as in a loft without a point.
- The edge without length that closes a side at the tip is `EdgeBetween`
  the tip and the side, so it takes no number from the edges between two
  sides.
- With `makes_planes` (`sweep-loft.md`) a flat side has no such edge.
- A loft without a point is named as before.

- Saved format: one new `NameTag` variant, `LoftTip`.
- User sees: a fillet on an edge running into the point survives moving the
  point, changing the profile and adding a corner to it.
- Tests: `tests/loft_to_point.rs`, `tests/loft_planes.rs`.

## 18. A closed loft

A closed loft (`sweep-loft.md`) has no caps. Its sides are
`LoftSide { section: 0, boundary }` after the fragments of the first section
they run through, by the history of the build. That is the name they have in
the open loft while every section has as many corners, so closing or opening
a loft keeps the picks on its sides. Where another section cuts a fragment,
its faces share the name and are told apart by their order along it.

Where a loft puts a flat ring on a plane (`makes_planes`), the seam across the
ring is gone. The two corners it ran between take their names from the edges
left at them. Its faces and rims keep theirs.

- User sees: a fillet on an edge along the ring survives a move of a section.
- Tests: `tests/closed_loft.rs`, `tests/loft_planes.rs`.

## 19. A numbered side of a loft that may be another one

Where the sections of a loft have different numbers of corners, some of its
sides, and the edges between them, are told apart only by a number given by
where they lie (`FaceAmong`, `EdgeBetween`, `Twin`). Another order of the
sections, or one of them drawn anew, can give that number to another side
while the name still exists.

- It concerns a pick on a loft whose name holds such a number, or has several
  subshapes numbered alike. Where its subshape no longer matches the stored
  fingerprint, and none numbered alike does either, the pick stays on the
  subshape its number leads to. It says "A pick was repaired from its
  position, check it." unless that one faces the same way and its middle lies
  at most a third as far from the old place as the middle of any other face, or
  edge, of the loft. So the shape of a saved project never changes by this, it
  only gains the warning.
- Looks right stores what the pick resolves to now, as for every repaired pick.
- A loft that moves as a whole, like one on a block that got higher, also warns
  once it moves further than that third, though the pick is on the right side.
  Each further change can warn again. Keeping quiet where the side has kept its
  size and no other has it would hide a wrong one: after a move of sections
  another piece of a straight section can be exactly as long.
- It holds for picks of later steps and for joints on the loft, also after a
  later step has cut or joined it.
- The third is measured, not derived. It compares with every side of the loft,
  since two edges from the same corner have different names and a pick can
  change from the one to the other.
- Left for later: names for these sides that hold no number. A side could be
  named after the fragments it touches on every section, from the kernel's
  history as in a closed loft. Saved names must still resolve, so it needs a
  mark on new lofts as `follows_turns` is one.
- Tests: `tests/loft_order.rs`.

## 20. Split pieces

A Split (`split.md`) leaves every name on the piece that stays the body and
renames every subshape of the others, so no two pieces share a name.

- `SplitOff { side, index }` holds the name in the whole body as its first
  parent. `side` is the side of the plane or face the piece lies on.
- `SplitCut { side, index }` names a face the Split makes, its first parent
  the seed of the body it split. It is wrapped in a `Twin { index: 0 }` whose
  second parent is a face beside it that no other cut face of its piece
  touches, of several the one with the fewest faces around it, then the
  smallest name. This also holds for the only cut face of a piece, as the cut
  may leave it and make another one. Cut faces without such a neighbor are
  numbered as twins by the faces around them.
- What lies on cut faces told apart this way is numbered apart: `untwined`
  still gives the shared name, which body ids hold, but `untwined_parents`
  and `unsplit` keep these twins.
- The last parent of both is what the piece is known by, so a name follows
  its piece and not the place the piece has among others. It is a face the
  body had that lies on no other piece, else such an edge, else such a
  vertex, else a face no other piece on the same side has. Of several it is
  one of the earliest step, so what is added later doesn't take its place,
  then the one whose corners stay farthest from the cut, so the plane passes
  the others first, then the smallest name. A face with a place among others
  in its name or its parents is never taken, an edge or vertex only while
  nothing else is numbered alike. The parent holds the name without numbered
  twins and without the `SplitOff` of earlier Splits, so names grow by a fixed
  amount per Split.
- Going straight to the faces no other piece on the side has is not enough.
  The piece that is alone on its side then goes by the shared top of a comb,
  which the next tooth has too.
- The build keeps, per piece, all faces no other piece on its side has
  (`SplitPieces`). A stored name or body id that no longer resolves is
  rewritten to what the only piece with that face is known by now
  (`NameRegistry::current_name`), also where it is a parent of a later name.
  Nothing of this is saved.
- The kept side is ordered by where the face, edge or vertex a piece is known
  by was registered, not by all its faces, since any of the others may move to
  another piece with the cut.
- The parents of these names and of a twin with a neighbor have a meaning by
  their place, so comparing names never sorts them. Else the side of a disc on
  a piece known by the shaft and the shaft on a piece known by that side would
  be one name.
- `index` is `None` for a piece known by something. The others on a side are
  numbered by their oldest face names, and that index counts as a place among
  others: a pick whose fingerprint matches another one follows it with a
  warning, as for `EdgeBetween`. One without any match stays where the number
  is and warns too, as the piece may have moved on with the number.
- A stored name that no longer resolves finds the subshapes holding it as
  the first parent of a `SplitOff`, as it finds twins (section 13). So a
  pick made before a Split was put in front of it stays on its face or edge
  on whichever piece has it.
- Saved format: two new `NameTag` variants, written only for Splits.
- Tests: `tests/split.rs`.

## 21. A Fillet or Chamfer edge a cut divides

A cut leaves the pieces of an edge under one name, and a pick made before the
cut may fit none of them better than the others: half of a 60 mm edge is not
like the edge that was picked. Then the name still resolves, but the repair of
section 10 refuses to choose. A Fillet or Chamfer doesn't have to choose,
since rounding all pieces is what the user asked for
(`NameRegistry::pick_pieces`):

1. When the reference finds no piece, every piece on the line of the picked
   edge is taken whose middle lies within the old length, or in whose length
   the old middle lies. Arcs compare the same way, by angle on their circle.
   Pieces a cut put on other bodies (`SplitPiece`) count too.
2. A pick made on one piece of an edge that was already cut stays on that
   piece, also when the cut moves, the body grows or the piece is cut again:
   the stored neighbors at its two ends bound it. When one of them is gone
   only the length counts.
3. When not all pieces are taken, the step builds and warns "A picked edge was
   cut into pieces and not all of them are rounded, check it." ("chamfered" on
   a Chamfer). That is so when the edge has grown since the pick and a piece
   lies outside its old length, and when the reference does find one piece, as
   after a cut through the whole body: the step rounds that one as it always
   did. Pick again opens the Edges field, where a click on a missing piece
   adds it. Looks right, offered when each such pick takes one piece, stores
   that piece. Both end the warning for good. After Looks right the pick is
   that piece alone, so a cut made shallower later doesn't bring the other
   half back.
4. When the kernel refuses the pieces of rule 1 beside other picked edges, the
   step builds without them and warns that the edge was lost.
5. A piece a later step refers to stays with that step, a suppressed one too:
   when rule 1 would take such a piece, the pick is lost as if the rule did
   not exist. So a part whose lost edge was rounded again by a second Fillet
   keeps its shape. A piece that rule 3 leaves out and a later step rounds
   doesn't warn. The sets of a Fillet with several radii keep their pieces from
   each other the same way.

The view lights the pieces the step takes (`ModelingViewportState::pick_is`),
and a click on one of them takes only that piece away: the others stay as
picks of their own. When rule 4 leaves the pieces out, the view still lights
them while the step warns that the edge was lost. When rule 5 does, it lights
the one nearest to the pick, as in any other field.

Edges on other curves than lines and circles, other steps than Fillet and
Chamfer, and names that no longer exist resolve as before.

- Saved format: none. A pick that found an edge before still finds that edge.
- User sees: moving a cut above a Fillet keeps both halves of the edge round.
- Tests: `tests/divided_edges.rs` here and in `cadara`.

## Tests

Sections 1 to 5, in `tests/pickable_names.rs` with one shared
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

Sections 6 to 9:
- Outline edit under a face sketch: a notch in the base sketch, the sketch
  on the cap still resolves with no error.
- A crossing line added before an existing crossing: a pick on the side
  face of a later fragment of that line still resolves to the same face.
- Fingerprint repair refuses an ambiguous candidate (two mirrored equal
  faces) and a different surface kind at the same place.
- A fillet boundary edge pick stays on the edge along the same neighbor
  after a dimension change that reorders the created face's edges.

Sections 10 to 12:
- Trim: the kept piece has the line's id and its horizontal constraint, and
  a side face pick on it still resolves.
- Split pieces plus a dimension change: a line splits a picked region, both
  halves are extruded (full mass), and still after a dimension moves the
  line.
- Repair by neighbors: a face pick whose name died and whose face moved
  beyond the fingerprint tolerance resolves through its neighbors.
- Lost picks (`tests/lost_picks.rs`): plates, brackets and channels with one
  side deleted and drawn again at random, straight, tilted or as an arc, also
  after it was moved, where a picked edge, corner or hole
  face never moves to another place, and a pick saved without its place
  is repaired as it was.
- Whole circles (`tests/resized_circles.rs`): a round rim resized and then
  cut into arcs, and the other circles and arcs that must not stand in for
  it.
- Lost joint snaps (`assembly-module/tests/redrawn_joints.rs`): the same for a
  joint, also on a copy of a pattern and inside a sub-assembly, and one saved
  without its place is repaired as it was.
- Picks from `rich_mesh` carry their neighbor names, and a step's
  dependencies leave out the adjacency steps.

## Saved format

The naming rules are part of what stored args mean: a stored `TopoRef` only
resolves right under the rules that produced it. Any change to tags,
fallback order or fragment keys needs a `Module::version()` bump and a
migration that rewrites stored names, which needs a rebuild per step.

## Decisions

1. A closed curve drawn later fully inside a picked region (a circle in an
   extruded plate) keeps both pieces, like a split, so no hole appears until
   the user re-picks.
2. A pick repaired through its neighbors shows a light warning in the step
   status ("A pick was repaired from its neighbors, check it.", or "from its
   position"), as a step warning through the existing warnings path. Looks right beside it
   stores the repaired subshape's current reference as one undo step, one
   for each piece of a cut edge, which clears the warning.
3. `SplitPiece { index }` orders the pieces of a split name by their names,
   not by size, so a dimension change that swaps sizes keeps the names on
   their bodies. Rule: compare the pieces by the
   timeline positions of the names on their faces (the step that
   registered each name, then its order within that step, which follows
   the sketch's entity creation order), oldest first.
   The first piece keeps the names and the body identity.
