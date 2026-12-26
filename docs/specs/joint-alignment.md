# Joint alignment: snap frames, edge and axis alignment, moving parts

Status: accepted, with the open questions decided as recommended.

Scope: what a joint snap is (origin and full orientation from stable
names), edge and axis alignment, the joint axis and angle, which part
moves, face centers that don't drift, the freedom a jointed part has left
for manipulator drags, the joint types of 0.1, and the solver changes in
`assembly-module`. The core (`assembly-module`, snap geometry in
`modeling-module`, candidates in `modeling-workspace`) is separate from the
UI, which lives in the Assembly workspace (`assembly.md`) and the
selection handles (`ux-core.md` section 2).

Builds on: `document-kinds.md` section 2 (the assembly module: instances,
joints by instance and stable name, the build with groups and the
Levenberg-Marquardt solve), `assembly.md` section 3 (joint flow, snap
markers, Rigid, Revolute, Slider), `naming.md` (every face, edge and vertex
has a name, vertices as `VertexOf`).

Input: joints feel weak: two edges on one line failed, the joint angle did
not work, there is no edges collinear mate. Then: inserted parts show the
manipulator on selection, drags edit the placement in place (no move
steps), jointed parts move only along their remaining freedom. Also: edge
and axis alignment, snap frames and the angle axis drawn, moving and fixed
from the grounded state, face center snaps that don't drift when holes
change.

## The case before this spec

A rigid joint between two straight edges of two blocks, picked on the
edges (an edge wins within 12 px, so the pick has no face):

- Both snaps are `EdgeMidpoint` with `on: None`. `geometry_frame` gives
  each a frame at the edge midpoint with Z along the edge, and `frame()`
  takes X from the part's X axis laid onto the plane across the edge.
- The rigid joint puts the moving frame on the fixed one turned 180 degrees
  about X (`facing`). The midpoints meet and the edges are on one line,
  running opposite ways. But the turn of each part about that line comes
  from projecting the part's X axis, which has nothing to do with the
  faces at the edge. So the blocks end up rotated about the edge into each
  other ("stacked into each other", manager repro), not side by side or on
  top of each other.
- `angle_deg` turns the moving part about the fixed snap's Z, here the edge
  line. That is the one turn the user can't see, and its zero is the
  arbitrary projected X, so 0 and 90 degrees look upside down or sideways.
- Picked on a face instead (`on: Some`), Z is the face normal but X is
  still the projected part X, so the edges don't line up either.
- A Slider between two bare edge snaps slides along the common line (Z), so
  it covers "edges on one line, free to slide", but with the same arbitrary
  turn about the line.

So the missing piece is not a new joint, it is snap frames whose
orientation comes from the geometry at the snap, and a joint axis the user
can choose and see.

## 1. Snap frames

A snap is an origin with X, Y and Z, all derived from named geometry of the
instance's source, in the source's frame (`modeling-module/src/snap.rs`,
`frame_at`). The part's X axis only fills in where the geometry leaves the
turn open. On a placed assembly it is the X axis of that assembly, unless
the instance is flexible: then it is that of the part inside that the snap
lies on, however deep, so the frame moves with that part (`assembly.md`
section 14).

| Snap | Origin | Z | X |
|---|---|---|---|
| `FaceCenter(face)` | centroid of the area inside the face's outer loop | outward normal | part X laid onto the face |
| `CircleCenter(edge)` | circle center | outward normal of `on`, else of the planar face it bounds, else the circle axis | part X laid onto the circle plane |
| `CylinderAxis(face)` | the axis point at the middle of the face's extent along it, on a threaded wall of all its strips (`thread.md`, Names) | the cylinder's or cone's axis | part X laid across the axis |
| `EdgeMidpoint(edge)` | edge midpoint | outward normal of `on` at the origin | across the edge into `on` |
| `Vertex { vertex, edge }` | the vertex | outward normal of `on` at the origin | across `edge` into `on` |
| `CylinderEnd { face, rim }` | the center of the cylinder's rim, `joint-snaps.md` | out of the material | part X laid across the axis |
| `SphereCenter(face)` | the center of the sphere, `joint-snaps.md` | the sphere's own axis, reversed in a hollow one | the sphere's own X axis |
| `Origin { axis }` | part origin | that axis | part X laid across it (as today) |

Y is always Z x X, so on edge and vertex snaps Y runs along the edge.
A snap saved before `Snap::oriented` reads a flat face's normal from its
plane axis, into the material on some revolved, mirrored and chamfered
faces (`saved-format.md` section 11).

- Edge and vertex snaps always have `on`: the face the snap was picked
  from. A pick on the edge itself takes the adjacent face the cursor ray
  hits, else the adjacent face facing the camera most. `on` may be curved
  (the normal is taken at the origin), so straight edges between a flat and
  a curved face work from either side. `on` must touch the edge, otherwise
  the snap fails with "The edge this joint used no longer touches its
  face".
- With X across the edge into the face, two edge snaps under a rigid joint
  (Z opposed, X kept) put the faces against each other with the edges on
  one line and both faces on the same side of it: block B sits on block A
  with their front edges flush, the goal. Flip and Angle reach the
  other three arrangements.
- `EdgeEnd { edge, end: u8 }` becomes `Vertex { vertex, edge }`, the vertex
  reference `naming.md` left open, so the end no longer depends on the
  edge's vertex order.
- `CylinderAxis` is new: a cylindrical face offers the centers of its
  circular rims (as today, its axis ends for joints in `joint-snaps.md`)
  and its axis, which also works for holes whose rims aren't circles (a
  hole through a curved wall).

```rust
// modeling-module/src/snap.rs, beside the two of joint-snaps.md
pub enum SnapGeometry {
    /// Centroid of a planar face's outer loop, holes ignored, Z along its outward normal.
    FaceCenter(TopoRef),
    /// Center of a circular edge.
    CircleCenter(TopoRef),
    /// Middle of a cylindrical or conical face's axis, Z along the axis.
    CylinderAxis(TopoRef),
    /// Middle of a straight edge, X into `on` across the edge.
    EdgeMidpoint(TopoRef),
    /// A vertex of `edge`, X into `on` across the edge.
    Vertex { vertex: Box<TopoRef>, edge: TopoRef },
    /// The part's origin, Z along one of its axes.
    Origin { axis: WorldAxis },
}
```

`Snap` keeps `instance`, `at` and `on` (`assembly-module/src/joint.rs`), beside
`oriented` (above) and `turned` (`assembly.md` section 14).
Every reference is a `TopoRef` (name, fingerprint, adjacency), and a snap
picked from assembly version 15 on also holds where each of them lay on its
part (`RefSelector::Near`), so snaps repair like every other pick
(`naming.md` section 10):
- When the picked side is drawn again, the joint only goes to what lies where
  the snap was picked. Of an edge or face cut into pieces it takes the
  nearest one, or the first ones that meet when it needs two, a corner and
  the edge that ends at it or an edge and the face beside it. The dialog and
  the Joints row say "Snap 1 was found by its position, check it."
- When nothing lies there, or nothing that meets, as when the corner was cut
  off, the joint fails with "The edge this joint used is no
  longer in the part. Pick the snap again." (or face, vertex) and never moves
  its part to another side. Rounding or chamfering a picked straight edge
  counts as that too, its two new edges are other edges.
- Rounding or chamfering a picked circle leaves a snap on its center or on
  the end of its cylinder where it was, with nothing to check. When no circle
  is left on the flat face, only a cylinder end whose wall is still there goes
  to where that wall ends now, with the warning (`joint-snaps.md`, What is
  stored).
- A click on the snap's own marker while its field is active picks it again
  where it is now, which ends the warning.
- Use the other face stores only the face anew, so an edge found by its
  position keeps its warning and its way of being repaired.
- A snap saved before that is repaired as it was, to the best candidate
  however far away, until it is picked again.

## 2. Face centers that don't drift

`FaceCenter` today is `Face::centroid()`, the center of the face minus its
holes, so it moves when holes change (the Pi case: 55.19 instead of 55
once the posts' holes stopped being symmetric). The origin becomes the
centroid of the area inside the outer loop alone: the face as if its holes
were filled. Adding, moving or resizing holes never moves it. Changing the
outline (a chamfer on an outer edge) still does, since the face itself
changed.

`occara` gains `Face::outer_wire()` (`BRepTools::OuterWire`), the center is
`Face::from_wires(&outer, &[])` then `centroid()`. Both never throw (wasm).
The hover marker in `rich_mesh.rs` uses the same function
(`snap::face_center`), so the marker and the joint never disagree.

## 3. The joint axis, angle and offset

```rust
pub enum JointAxis { X, Y, Z }

pub struct Joint {
    pub id: Uuid,
    pub name: String,
    pub kind: JointKind,
    /// The joint holds `first`'s frame on `second`'s, turned to face it.
    pub first: Option<Box<Snap>>,
    pub second: Option<Box<Snap>>,
    /// The axis of `second`'s frame the motion runs about or along, and the angle turns about.
    pub axis: JointAxis,
    /// Shift of the first snap in the second snap's frame.
    pub offset: [f64; 3],
    /// Turn about the joint axis.
    pub angle_deg: f64,
    pub flip: bool,
    // Added since: the tilt of a Ball, the limits, the expressions of its
    // numbers and `together` (`assembly.md` section 3).
}

pub enum JointChange { SetKind(JointKind), SetFirst(..), SetSecond(..), SetAxis(JointAxis), SetOffset(..), SetAngle(f64), SetSwing(Swing), SetFlip(bool), SetLimits(JointLimits), Rename(String), SetExpression(..), SetTogether(bool) }
```

- `moving` and `fixed` become `first` and `second`, since which part moves
  comes from grounding (section 5), not from the field. The relation is
  symmetric: the build moves whichever side is free.
- `axis` defaults to Y (along the edge) when the second snap is an edge or
  vertex snap, Z otherwise. Picking a new second snap resets it to the
  default unless the user changed it in this draft.
- The angle turns about the joint axis for every kind, so for a Rigid joint
  on two faces it spins the part on the face (axis Z), for a hinge on an
  edge it opens it (axis Y). The rest position of a free motion is the
  angle and the offset along the axis.
- `facing` stays the 180 degree turn about X (Z opposed, X kept), identity
  with Flip.

Edge and axis alignment are then joints on these frames, no separate mate:

| Wanted | Snaps | Joint |
|---|---|---|
| Edge on edge, faces flush | two edge snaps | Rigid |
| Edges on one line, sliding | two edge snaps | Slider, axis Y |
| Edges on one line, sliding and turning (edges collinear) | two edge snaps | Cylindrical, axis Y |
| Hinge along an edge | two edge snaps | Revolute, axis Y |
| Coaxial, fixed | circle centers or cylinder axes | Rigid or Revolute |
| Coaxial, sliding and turning (pin in a hole) | circle centers or cylinder axes | Cylindrical |

## 4. Joint types for 0.1

Rigid, Revolute, Slider and Cylindrical. Cylindrical is new: it leaves the
turn about and the shift along the joint axis free, the residuals Revolute
and Slider already have combined, and coaxial pins and collinear edges need
it. Planar, Ball and joint limits came later (`assembly.md` sections 3 and
9).

## 5. Which part moves

Decided from grounding when the build applies the joint, as
`BuildState::join` already does, without a note in the dialog:

1. If one side's group is grounded (the instance or a part joined to it),
   the other side's group moves.
2. If neither is, the first snap's group moves (Fusion's rule).
3. If both are, in different groups: `JointError::BothGrounded`. In the same
   group the joint closes a loop and the solver moves what isn't grounded,
   as today.

`BuiltAssembly::joint_moves: Vec<(Uuid, Option<Uuid>)>` holds per joint the
instance its angle and offset move in the finished group, `None` when it
closed a loop. The UI marks that part instead of explaining a swap.

## 6. Remaining freedom and drags

```rust
pub enum Freedom {
    /// Grounded, rigidly fixed to a grounded part, or held by a loop: drags don't move it.
    Held,
    /// In a group that isn't grounded, whose joints leave it no motion: a drag moves `root`'s placement, its group follows.
    Free { root: Uuid },
    /// Placed, with the parts rigidly fixed to it, by a joint: it moves only about or along the joint axis.
    Joint { joint: Uuid, axis: Isometry3<f64>, turns: bool, slides: bool, across: Option<[Vector3<f64>; 2]>, ball: Option<BallFrame> },
    /// Held by joints in a loop that leaves motion, `joint` the one that places it.
    Linkage { joint: Uuid, turns_about: Option<Isometry3<f64>> },
}

impl BuiltAssembly {
    pub fn freedom(&self, instance: Uuid) -> Freedom;
}

impl Joint {
    /// The changes of a drag that leaves the joint at `angle_deg` and `offset` along its axis.
    pub fn dragged(&self, angle_deg: f64, offset: f64) -> Vec<JointChange>;
}
```

- `Joint { axis }` is the joint axis in world coordinates (Z along it,
  origin at the second snap), so the manipulator can sit there. `turns` is
  set for Revolute, Cylindrical, Planar and Ball, `slides` for Slider and
  Cylindrical, and `across` holds the two directions a Planar part slides in.
  `ball` holds the center and the untilted axis a Ball part turns about,
  while `axis` tilts with the part.
- `Joint` freedom is that of the joint next to the pressed part and the
  parts Rigid joints fix to it, on the way to ground, whatever other joints
  hang parts on them. Parts of a loop that leaves motion are `Linkage` and
  move together (`assembly.md` section 7).
- A drag edits in place, as decided: a free part commits one
  `EditInstance { MoveNumbers }` on release, a jointed part the `EditJoint`
  changes `dragged` returns (`SetAngle`, `SetOffset`). One undo entry per drag,
  no draft, no new row. While dragging, the session previews the value and
  nothing reaches the log. `supersedes` already merges repeated
  `MoveNumbers`, `SetAngle` and `SetOffset` of one item inside an edit
  draft.
- This replaces `assembly.md` decision 3 (session only joint motion): the
  dragged angle is the joint's stored rest angle, the same number its
  dialog shows.

## 7. Solver changes (`assembly-module`)

- `JointConstraint` gains the joint axis. `error` conjugates the frame
  error into the axis frame (the turn taking Z onto X, Y or Z), so
  `residuals` keeps working on Z for every kind and the rest position
  turns about the chosen axis.
- `JointKind::Cylindrical` residuals: shift across the axis and tilt of
  the axis, `[t.x, t.y, 0, tilt.x, tilt.y, tilt.z]`. `JointKind::Planar`:
  shift along the axis and tilt of it, `[0, 0, t.z, tilt.x, tilt.y, tilt.z]`. `JointKind::Ball`: the
  shift alone, `[t.x, t.y, t.z, 0, 0, 0]`.
- `join` takes frames from the new `frame_at`, records `joint_moves`, and
  keeps its grounding swap. Nothing else in propagation or the
  Levenberg-Marquardt solve changes.
- `freedom` reads the groups and `joint_moves` the build recorded, it never
  solves.

## 8. Picking and drawing (UI)

Candidates (`modeling-workspace`, `model_picks.rs`):
- Over a planar face: its center, its straight edges' midpoints and
  vertices with `on` set to the face, its circular edges' centers. Over a
  cylindrical or conical face: its rims' centers and its axis. Over
  another curved face: its edges' snaps. Off the model, over an edge
  (12 px): the candidates of the face the view shows 3 px across it, else
  of the face along it that faces the camera most. The face is the hovered
  one and is tinted where the view shows it at the cursor. On a planar face
  the nearest within 16 px wins, else its center. On a cylinder or cone the
  rim whose edge lies nearest on screen wins while the cursor is within
  16 px of it or in the third of the face next to it, else the axis. On
  another curved face the nearest wins. While Snap 2 picks, the faces of
  Snap 1's instance take no hover (`Inbox::snaps_skip`)
  when the assembly shows another instance. While the other snap is on a
  copy of a pattern, the other copies light up nothing either, but a click
  on one still says why it is refused (`Inbox::snaps_refused`).
- The frame of a candidate comes from `snap::frame_at` on the candidate
  snap, the same code the build uses.

Drawn while picking:
- The hovered candidate shows a triad at its origin: X red, Y green, Z
  blue, 40 px, Z thicker, with its name beside it ("Circle center", "Face
  center", "Edge midpoint", "Corner", "Cylinder end", "Cylinder axis").
  Hollow markers for the other candidates as today.
- A picked snap keeps a smaller triad. Once both are picked, the joint axis
  is a line through the second snap along `axis` in `ACCENT`, with an arc
  arrow around it when the kind turns (or the angle is not 0) and a double
  arrow along it when it slides. While the offset arrow shows, the line ends
  at that arrow's start without the double arrow, and a plus marks its tip.
- The part that moves (`joint_moves`) is outlined in `ACCENT`.

Dialog (its limits are in `assembly.md` section 9):

```
┌ Joint ─────────────────────────────────────┐
│ Snap 1   [ Shaft: circle center, moves  ✕ ] │
│ Snap 2   [ Housing: cylinder axis       ✕ ] │
│ Motion   [ Rigid | Revolute | Slider ]      │
│          [ Cylindrical | Planar | Ball ]    │
│ Axis     [ X | Y | Z ]                      │
│ Offset                             [ 0 mm ] │
│ Angle                              [ 0 °  ] │
│ Limits                                      │
│ [ Flip ]                                    │
├──────────────────────┬──────────────────────┤
│        Cancel        │        Accept        │
└──────────────────────┴──────────────────────┘
```

- "moves" in a chip names the part the build moves, no extra line. The Axis
  segment shows X, Y and Z in the triad colors. `Offset` edits the offset
  along the joint axis.

Handles on selection (`assembly.md` section 2): `Free` shows the full
manipulator at the middle of the part's box, `Joint` a turn arc about the
joint axis (turns) or an arrow along it (slides), and `Held` a lock mark
whose tip names what holds the part.

## 9. Debug driver

In the Assembly workspace: `msg jtype:<rigid|revolute|slider|cylindrical|planar|ball>`,
`msg jaxis:<x|y|z>`, `msg value:offset=<mm>`, `msg value:angle=<deg>`,
`msg flip` (existing), snaps picked with `move`/`press`/`release`. `dump`
logs per joint its kind, axis, both snaps (kind, instance, world origin, X
and Z), the instance it moved and its error, the hovered candidate with its
frame, and per instance its freedom (`held`, `free`, `turns`, `slides`,
`turns+slides`). The core is tested without the driver.

## Acceptance criteria

Core tests (`assembly-module/tests/joints.rs`, `modeling-module/tests/`),
on unit cubes A (grounded) and B placed beside it unless said otherwise:

1. Rigid between A's top front edge (picked from the top face) and B's
   bottom front edge (from the bottom face): B sits on A, B's bounding box
   is A's raised by 1, the front edges on one line.
2. The same picks made on the bare edges with the cursor over the top and
   bottom faces give the same `on` and the same placement.
3. Angle 90 on that Rigid joint (axis Z) turns B on A's top face about the
   vertical through the edge midpoint, B's corners land where the rotation
   puts them.
4. Slider, axis Y, offset 0.3 along Y: B's front edge stays on A's front
   edge line, shifted by 0.3. Cylindrical, axis Y, angle 30: the edges stay
   collinear, B turned 30 degrees about the line.
5. Coaxial: a pin and a plate with a hole, Cylindrical between the pin's
   rim center and the hole's cylinder axis, offsets 0 and 5: the pin's axis
   lies on the hole's axis both times.
6. A plate with two holes, face center snapped, then one hole moved: the
   face center is unchanged (55.0 in the Pi case, not 55.19).
7. The first snap on grounded A, the second on B: B moves, A's placement is
   unchanged, no error, `joint_moves` names B.
8. `Vertex` snaps: the frame is at the vertex, after an edit that reverses
   the edge's vertex order it is still at the same vertex.
9. `freedom`: B revolute to grounded A is `Joint { turns }` with the axis
   through the second snap. Rigid is `Held`. A free B with no joints is
   `Free`. B in a loop that leaves no motion is `Held`.
10. `Joint::dragged(old + 30, offset)` on a Revolute gives
    `SetAngle(old + 30)`, and the build turns B by 30 degrees.
11. A snap whose `on` face no longer touches its edge fails with the "no
    longer touches its face" error.

UI (driver): hover an edge, `shot` shows the triad with Y along
the edge and Z out of the face under the cursor. After two picks, `shot`
shows the axis line and the arc. Pick the grounded part first: no swap
note, the other part's chip says "moves".

## Decided questions

Decided as recommended below.


1. Default arrangement of two edge snaps under a rigid joint: faces on the
   same side of the shared line (B on A, as specified), or on opposite
   sides (B beside A, touching only along the edge)? Recommendation: same
   side, it is what "two edges on one line" means for stacking and
   aligning blocks, and Angle 180 or Flip reaches the other.
2. Drags of a jointed part: store the dragged angle and offset in the
   joint (as specified) or keep them session only (`assembly.md` decision
   3)? Recommendation: store them, drags were asked to edit in
   place, and a hinge left open where the user put it is what Fusion's
   captured positions give without a timeline row.
3. Chains (a part placed through several joints): `Held` in 0.1, or drag
   them through the solver with a soft pull like sketch drags?
   Recommendation: `Held` in 0.1. Assemblies in 0.1 are small, and solving
   chains needs a drag residual and a second solve pass in
   `joint_solver`, better added with joint limits.
