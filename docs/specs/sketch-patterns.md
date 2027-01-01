# Sketch patterns: mirror, linear and circular copies inside a sketch

Scope: live mirror, linear and circular patterns of sketch curves: the saved
data, how copies take part in solving, copy identities and the references
built on them, the toolbar and dialog, and editing or deleting a pattern.

Builds on: sketch drafts and their undo checkpoints, the constraint glyphs and
selection rules (sketch.md), selection fields, `value_field` with expressions
and parameters, region references (`RegionRef`) and topological names.

Replaces: the "sketch patterns" entry of sketch.md's out of scope list. Feature
patterns (the `Pattern` step) are unchanged.

## Decision: copies are dependent solver points, not constrained free points

A pattern owns its copies. Each copy is a real sketch point, line, circle or
arc stored like drawn geometry, so profiles, picking, snapping, rendering,
constraints and dimensions treat it like any other curve. What differs is how
the solver sees it.

Chosen (SolveSpace's step and repeat works this way): a copy point is not a
solver variable. The solver computes it from its source point on every
residual evaluation: translated along a line, rotated about a point, or
mirrored across a line. A copy circle or arc shares the radius variable of its
source. Constraints on copies read the computed positions, so the numeric
Jacobian differentiates through the transform and a dimension on a copy drives
the source.

Rejected: copies as free points tied to their source by transform constraints
(Fusion and SolidWorks model mirror this way). Users would see the same
behavior, but:
- Every copy point adds two variables and two equations. The numeric Jacobian
  costs O(n²), `analyze` and `determined` decompose it, and the DOF line and
  the curve coloring run them whenever the sketch is drawn. A 5 x 5 grid of
  slots adds hundreds of variables.
- A copy arc's endpoints are already fixed by the transform, so its two
  radius equations repeat each other. `analyze` reports a fully constrained
  system with repeated equations as `Redundant`, which the dialog shows as
  "Over defined". Avoiding that needs per-kind exceptions.
- DOF stays correct only as long as the rank estimate is right. Dependent
  points add no variables and no equations, so DOF is exact by construction.

Rejected: copies computed after the solve. They could not be constrained or
dimensioned against, which is required.

## 1. Data model (`modeling-module`)

`Sketch` gains `patterns: Vec<(Uuid, SketchPattern)>`.

```rust
pub struct SketchPattern {
    /// Lines, circles, arcs and projected edges to copy.
    pub sources: Vec<Uuid>,
    pub kind: PatternKind,
    /// Copies of copies have ids of their own. On in every new pattern.
    pub mixed_ids: bool,
}

pub enum PatternKind {
    Mirror { axis: Uuid },
    Linear { first: PatternRow, second: Option<PatternRow> },
    Circular { center: Uuid, count: u32, angle: f64, spread: AngleSpread },
}

/// Copies along a line, the source counted as the first of `count`.
pub struct PatternRow { pub direction: Uuid, pub count: u32, pub spacing: f64 }

pub enum AngleSpread {
    /// `count` instances spread evenly over `angle`. At 360 degrees the last
    /// copy stops one step short of the source.
    Total,
    /// `angle` between neighboring instances.
    Step,
}
```

- `axis` and `direction` are any line of the sketch, including `X_AXIS`,
  `Y_AXIS` and projected edges. Copies run from the line's start toward its
  end, a negative `spacing` runs backward. `center` is any point, including
  `ORIGIN` and projected points. Sources may be drawn on projected points.
  Counts include the source, like the `Pattern` step. A negative `angle`
  turns clockwise.
- Copies are stored in `points` and `entities` (and `construction`) like
  drawn geometry, with positions the pattern derives.
- New changes: `SetPattern { id, pattern }` adds or replaces a pattern,
  `DeletePattern { id }` removes it. Undo names: "Mirror", "Linear pattern",
  "Circular pattern", "Del pattern".

One invariant, kept in `Sketch::apply_change` after every change: the stored
copies are exactly the ones the patterns generate from the sources present.
Reconciling, pattern by pattern:
1. Sources that no longer exist are dropped from `sources`. A pattern without
   sources, or whose axis, direction or center is gone, is removed. A notice
   names it when the user deleted something else (`sketch.md`, What an edit
   takes along). If reducing Count removes a line snapped to a copy, a
   pattern that used that line goes in the same undo step. Accept names it.
2. Copies the pattern no longer generates are removed, with the constraints,
   dimension labels and expressions that reference them (the same cascade as
   `DeleteEntity`).
3. Missing copies are added. Every copy's position and radius is set from its
   source through the transform, and a copy is construction exactly when its
   source is.

Edits aimed at a copy (`DeletePoint`, `DeleteEntity`, `SetPointFixed`,
`SetConstruction`) are ignored, and Trim refuses copies. Deleting a pattern
deletes its copies, never its sources. A pattern makes at most 500 instances,
all directions together.

All patterns of a sketch make at most 100,000 points and curves together
(`MAX_COPIES`). The first pattern that would pass it and those after it stay
in the sketch and make none until there is room again. The pattern dialog
can't be accepted past it ("The patterns of this sketch would make too many
copies."), and a sketch that gets there another way warns in its status
block and on its Design tree row: "The patterns of this sketch make too many
copies, so the last ones make none."

Copies are placed from their sources, so only structural changes (adding or
deleting curves, construction, patterns) reconcile in full. A `MovePoint` or
`SetCircleRadius` only re-places what follows from that point, solver
results that become changes leave copies out, and the walk writes a solve
back at once and places the copies, also after it resolves projected edges
and points.

A curve drawn on a copy can be copied again, a polygon can sit on a copy, and
a mirror line, a direction or a center can be drawn on one. So the polygons
and patterns of a sketch are placed in the order they depend on each other
(`Sketch::placement_order`), those that do not depend on each other in the
order they were made. A pattern can also copy a line that starts on one of its
own copies, which takes a second round for the copies of that line.

A direction, mirror line or center can't move with the pattern's own copies,
also not by way of a polygon or another pattern, since placing the copies
would move what they are placed from. The dialog refuses such a pick:
"Direction can't move with the copies this pattern makes."
(`Sketch::follows_copies_of`). An Offset refuses such a curve in Curves for
the same reason, also in a box or a region, since the copy of a corner lies on
the offsets of both its curves. Trim ends such a line on a point of its own,
held on the curve that cut it, and not on a copy that moves with the line.

A sketch from before this rule, or the joined edits of two windows, can still
hold one. Its copies are placed once for each change that sets the pattern or
moves a point or radius they are placed from, so a drag that moves both ends
of a line places them twice. The solver holds them still. The walk takes them
from the stored sketch and places them once when its own solve moved what they
are placed from by more than 1e-6 mm, as a parameter does. So a sketch is built
where it is drawn, and building it again ends in the same place.

`Sketch::settles` turns this placing on, for the whole sketch and for good.
The change `SketchChange::SettleCopies` sets it and carries nothing else, so
it never undoes what another window did to a pattern. It comes with the first
edit that needs it, before the other changes of that edit and in the same undo
step (`Sketch::settling_change`), when
something in the sketch is placed from a polygon or a copy and the edit
- sets a pattern or polygon,
- would leave a copy behind,
- or is any edit of a sketch with a pattern measured from its own copies.

A sketch without the flag is placed as the builds before version 28 of the Part
module did (saved-format.md section 11): each change places the polygons and
then each pattern once in the order they were made, and `MovePoint` only the
patterns that copy or measure from that point, so copies of copies can stay
behind.

Setting a parameter also brings the flag to each sketch that is solved for it,
directly or through other parameters, since the stored sketch does not show
what stays behind there (`PersistentData::settled`). A parameter of an
assembly does the same for its inline parts that read it, in the same undo
step (`PersistentData::settled_for_outer`). Two things wait for the next edit
of an old sketch: copies left behind by a projected edge that moved, and by
the parameter values of a single instance.

Pattern values take expressions: `Input` gains
`SketchPattern { pattern: Uuid, value: PatternValue }` with `PatternValue`
`Count`, `Spacing`, `SecondCount`, `SecondSpacing` and `Angle`, using the
ranges and hints of the `Number` with the same name. A parameter changing
a count adds or removes copies in the walk. When both counts change,
the limit of 500 applies to their new product, even when one new count
would exceed it with the other direction's old count.
`Step::solves_in_walk` includes live pattern inputs, and the
values the walk resolved follow into the stored sketch on the next edit, like
dimension values do.

## 2. Solving (`sketch-solver`, `sketch_solve`)

`System` gains dependent points:

```rust
pub fn add_translated_point(&mut self, base: PointHandle, along: (PointHandle, PointHandle), distance: f64) -> PointHandle;
pub fn add_rotated_point(&mut self, base: PointHandle, center: PointHandle, radians: f64) -> PointHandle;
pub fn add_mirrored_point(&mut self, base: PointHandle, axis: (PointHandle, PointHandle)) -> PointHandle;
```

`System::point` computes them from their inputs, which may be dependent
points themselves. They own no variable slots, so `solve`, `analyze` and
`determined` see only real variables. `Determination::point` reports a
dependent point as pinned when no remaining freedom of the variables moves
it.

`translate` in `sketch_solve` maps each copy point to a dependent point:
- Linear: instance `(i, j)` is the source translated `i * spacing` along the
  first direction, then `j * spacing` along the second (a dependent point of
  instance `(i, 0)`).
- Circular: instance `k` is the source rotated `k * step` about the center,
  `step` from `angle` and `spread`.
- Mirror: the source mirrored across the axis. A mirrored arc swaps its start
  and end, since mirroring reverses its counterclockwise direction.

Copy circles and arcs reuse their source's radius scalar and get no
`PointAtRadius` constraints of their own. The dependent points of polygons
and patterns are added in the order they are placed (section 1), and copies
that move what they are placed from are fixed points. In a sketch without
`settles` the corners of every polygon come before the copy points of each
pattern, and once more after the last pattern. `solve_sketch` still reports
copy positions and radii for previews, while the changes committed from a
solve leave copies out. The transforms live once in `sketch_solver::transform`,
shared by the solver and by placing copies outside a solve.

A pattern alone never over defines a sketch, since copies add no freedom and
remove none. Constraints on copies follow the existing rules: a contradicting
one is refused (sketch.md rule 16), a repeated one is not added (rule 17).
Editing a pattern so that constraints on its copies contradict shows the
conflict prompt and disables Accept.

## 3. Identities and references

A copy's id is derived, never random:
`mixed_copy_id(pattern, source, instance) = pattern XOR mix(source) XOR salt
XOR index`, where `index` packs the instance, `i | j << 16` for linear
patterns, `k` for circular ones, `1` for a mirror, and `mix` is a fixed
function of 128 bit integers that can be undone (odd factors and shifts),
the same on every platform. Mixing the source keeps the number of a polygon's
corner or side in it apart from the instance. Copy points derive from
their source point ids the same way, so copies of curves that share a point
share the copied point, and a copied rectangle stays one closed loop.

Patterns saved before version 28 of the Part module lack `mixed_ids` and turn
the source by 64 bits in place of mixing it (`copy_id`). A copy of a copy is
turned twice, which puts the source's own low bits back where the instance
goes. So instance `j`
of a line drawn on the copy of a polygon's corner `k` ends on the same point
as instance `m` of one on corner `n` when `k XOR j = n XOR m`, and the copied
lines come out torn. Picks and constraints hold these ids, so such a
pattern keeps them for good, also when it is edited. Deleting the pattern and
making it again repairs a torn sketch.

Consequences:
- Instances that survive a count change, a value change or a source edit keep
  their ids. Region keys (`CurveFragmentKey { entity, .. }`), extrude names
  (`ExtrudeSide`, `ExtrudeCapEdge`, ...), projections and fillets built on
  them keep resolving.
- `RegionRef` gains `pattern: Option<PatternRegion>`, recorded at pick time
  against the sketch the walk built: the pattern a region is an instance of
  (every fragment of its boundary copies instance `k`, instance 0 being the
  sources), and whether the selection holds that region in every instance.
  A copy region whose curves are gone is reported missing and never repaired
  by probe or boundary overlap, whether the count dropped, the pattern was
  deleted or a curve left its sources. Without this, a removed slot's probe
  would land in the plate around it and the cut would take the whole plate.
  A region that only has copies among its holes (the plate) repairs as
  before.

Features following the count: a reference recorded as picked in every
instance selects that region in every current instance and skips instances
the pattern no longer makes (recognized by solving the XOR for each source),
so a cut through every slot follows when the count changes, also when a
parameter drives it. References to other removed copies stay missing (the
step shows its missing region error), which is the only reference that
breaks.

Every way to a pick records this through `Sketch::region_picks`: a click,
the selection a tool opens with, Finish and extrude and the single region a
tool picks itself.

A curve outside the pattern may end inside one copy or cross its edge once
without dividing it, like a line drawn to the center of one hole. That copy
still counts as the same region, so the picks follow the count. A pick saved
before `RegionRef::must_keep_half` (`saved-format.md`) follows only when such
a cut is in every copy, as it did.

A curve that divides a copy makes regions of its own, which are no copies.
Picks made with a divided copy don't follow: a higher count adds nothing, and
a lower one that removes a picked copy shows the missing region error. When a
copy is divided after picks that follow were made, the step shows that error
until its regions are picked again.

## 4. UI (`cadara`, `modeling-workspace`)

Toolbar: a `Pattern` group between Modify and Constrain with `Mirror`,
`Linear` and `Circular`.

```
┌ Linear pattern 1 ────────────────┐   ┌ Circular pattern 1 ──────────────┐
│ Type  [Mirror|Linear|Circular]   │   │ Type  [Mirror|Linear|Circular]   │
│ Curves    [ Pick curves        ] │   │ Curves    [ 4 selected       ✕ ] │
│ Direction [ X axis           ✕ ] │   │ Center    [ Origin           ✕ ] │
│ Count     [ 3                  ] │   │ Count     [ 6                  ] │
│ Spacing   [ 10 mm       ] [Flip] │   │ Angle     [ 360 °       ] [Flip] │
│ Second direction [ none        ] │   │ Angle is  [In total|Per copy]    │
│ Pick the curves to copy.         │   ├────────────────┬─────────────────┤
├────────────────┬─────────────────┤   │    Cancel      │     Accept      │
│    Cancel      │     Accept      │   └────────────────┴─────────────────┘
└────────────────┴─────────────────┘
```

- One dialog with a `Type` segment, like the `Pattern` step dialog. Each
  toolbar button opens it on its type, switching type keeps the curves. It
  takes the Sketch dialog's place while open and gives it back on Accept or
  Cancel. Opening it ends the drawing tool
  and a running Line chain. While it is open, the Draw, Trim, Extend,
  Construction, Project and constraint tools are greyed with "Press Accept
  or Cancel in the open dialog first" and their keys and Delete do nothing,
  since Cancel would take back what they drew. For the same reason a drag on
  a point or curve moves the view, the values of dimensions and offsets are
  greyed with that tip, and constraint glyphs take no click. Picking curves,
  the dialog's own handles and the camera go on. A value field open when the
  dialog opens keeps what was typed first, so Cancel leaves it, and text it
  can't read keeps the field open and the dialog closed. All of this holds
  for the offset, fillet, chamfer and polygon dialogs too.
- Editing a stored pattern keeps its type, as in Fusion, since its copies
  derive from it: the dialog shows the type as text in place of the segment,
  and the toolbar buttons of the other types are greyed while it is open.
- Fields: `Curves` (sources), then per type `Mirror line`; `Direction`
  (default X axis), `Count` (3), `Spacing` (10 mm) with `Flip`, and an
  optional `Second direction` that adds `Count 2` and `Spacing 2` once picked;
  `Center` (default Origin), `Count` (6), `Angle` (360°) and `Angle is`,
  which says whether that angle is `In total` (`AngleSpread::Total`) or
  `Per copy` (`Step`). Number
  fields take expressions and parameters like every other field.
- The prompt stands above the footer, as in a step dialog, and asks for the active field only while it is empty: a filled
  one leaves it to what the pattern still needs, or to setting the values
  and pressing Accept.
- Picking follows the selection field rules: clicks go to the active field.
  Curves toggle, the line and center fields hold one pick and end picking
  once a click fills them, like a step dialog's `End face`. Invalid picks are
  ignored and the prompt blinks: copies as curves, with a notice to pick
  the curves they copy, the pattern's own curves or any copy as line or
  center. Projected edges are curves like drawn ones (section 6). A curve
  drawn on a projected edge takes a click on them, also in a region click
  (`Profile::tracing`), the projection a click beside it. A center click on a
  point of the pattern's own curves takes another point on the same spot
  instead, so a circle centered on a projected corner turns about the corner
  (`SketchPattern::center_pick`).
- `Curves` takes several curve sets (a slot and a hole, several circles),
  all copied by the same transform.
- A regular polygon (`docs/specs/sketch-polygons.md`) goes into `Curves`
  whole: a click on a side, a click inside it, a region it bounds, a box
  or a selection made before the dialog adds all its sides and its
  construction circle (`SketchPattern::copy_set`), and a click on a side
  of a polygon the pattern copies removes them all. The field and the
  plate's tooltip name it once ("Polygon 1"), so a hexagon alone reads
  "Polygon 1" and a hexagon with a line "2 selected". A side that is the
  Mirror line or a Linear direction stays out, picked before or after the
  polygon, and goes back in once another line takes its place. An Offset still takes the chain of sides clicked
  (`docs/specs/sketch-offset.md`).
- A click inside a closed region of the sketch, away from its curves, also
  near the origin or an axis, picks the region while `Curves` is active
  (`SketchPattern::toggle_region`), like picking a profile in Fusion: it
  adds every curve bounding the region (its holes included) that the
  pattern may copy, a curve drawn on a projected edge in its place. Once
  the pattern copies each of them, the click removes
  them, except the curves of every other region the pattern copies whole,
  so in a rectangle split into A and B, picking A, B and A again keeps all
  of B, the shared middle line included. Which regions it copies whole is
  judged on the sketch without the copies of every pattern, so a copy
  crossing B changes nothing, and the click removes the curves of the
  whole region copies cut the clicked one from, also a click inside
  another pattern's copy. A region bounded by
  the same curves as the clicked one (two halves of a projected face split
  by one line) keeps none. Hovering a region highlights the
  curves bounding it, which is what a click adds, while a click that
  removes may keep some of them or take more, as above. A region
  bounded only by copies shows no hover and is an invalid pick with their
  notice, and so is a click that changes nothing.
- Preselection: curves selected before pressing a button fill `Curves`, and
  the next field becomes active. Selected curves `Curves` refuses stay out
  and the dialog opens with the notice of the first of them. For Mirror a selected construction line
  (the last one picked) fills `Mirror line` instead, and `Curves` stays
  active. Without one, a region click or a box that adds curves to a Mirror
  with no mirror line yet makes `Mirror line` active, while a click on a
  single curve keeps `Curves` active for more.
- Live preview: every field change replaces the dialog's previous preview
  step with a new one built from the sketch as the dialog found it, so copies
  appear and move as real geometry while typing, and a count passed on the
  way never deletes constraints or curves on the copies it would remove.
  A pick that changes a complete pattern frames the sketch like an opening
  dialog when the copies reach under a panel or out of the view, so a
  Circular pattern about a far Center shows its copies at once. The end
  of a handle drag (section 5, and the Offset's) frames the same way, never
  the drag itself.
  Accept leaves one undo step and names in a notice what the change took
  along ("Circular pattern 1 removed Line 1", a line drawn on a dropped
  copy). Cancel and Undo revert
  to the checkpoint, Esc stops the active field first when it holds a pick
  and cancels next unless the dialog has changes.
  Accept is disabled until curves (and the mirror line) are picked, while a
  number is invalid, or while the pattern contradicts constraints on its
  copies.

In the sketch:
- A pattern is one glyph plate, not a list of generated constraints, since it
  is not in `constraints`. The plate sits beside its first source and shows
  under the glyph visibility rules: hovering a source or copy, or Show all
  constraints. Tooltip: "Linear pattern 1: 3 x 2 of Line 1, Line 2, Arc 1".
- Hovering the plate highlights sources and copies. Clicking selects the
  pattern and shows `Edit` and `✕` beside the plate, like a selected
  constraint shows `✕`. Delete removes it.
- Copies draw, pick, snap and take constraints like drawn curves. Dragging a
  copy moves its source through the solver. Delete and Construction skip
  copies, and the prompt says "Copies belong to Linear pattern 1. Edit or
  delete the pattern." Trim and Extend change no copy and say so
  (`sketch-trim.md`). A selection
  of copies of one pattern offers `Edit pattern` (`Edit offset` for an
  offset) in the suggestion bar, and neither Delete nor Construction. A
  selection of sources no other pattern copies offers it first too, and a
  double-click (Select tool) on a copy or such a source opens the dialog
  (`Sketch::pattern_owning`).
- The copies of a polygon are plain pattern copies of its sides, corners,
  circle and center, so they stay a regular polygon placed by the
  pattern: a drag, a dimension, a side count change or a new Fit of the
  polygon moves them too. A side count change gives the pattern the new
  sides in place of the old, leaving out a side it mirrors about or runs
  along (`Sketch::follow_polygon_sides`). A side count that drops the
  side a Mirror or Linear pattern uses as its line or direction, or the
  corner a Circular one turns about, removes the pattern with its copies,
  as deleting that line does: the Polygon dialog warns before Accept ("Changing
  to 5 sides removes Mirror 1 because its mirror line disappears."), Accept
  shows the same words as a notice, and one Undo brings back the pattern
  with the old side count. The copies have no Polygon dialog of their
  own, and a double-click on one opens the pattern. The original keeps
  its dialog. Deleting the polygon deletes its copies like any source, and
  the pattern with them when it copied nothing else. Take control of the
  original leaves the pattern copying its now plain lines and circle. A
  region inside a copy is a region like any other, so an Extrude of it
  follows the side count. An Offset's copies of polygon sides still read
  as plain curves for regions (`docs/specs/sketch-offset.md`).
- The DOF line needs no change: copies add no freedom.

## 5. Drag handles (`modeling-workspace`, `cadara`)

While the pattern dialog is open on a linear or circular pattern that has
its curves and its direction or center, the view shows drag handles on the
pattern, like Fusion's pattern manipulators. A mirror has no values and no
handles, and an offset has its own distance handle
(`docs/specs/sketch-offset.md`). The handles sit on the sketch plane and draw on top, in the value
handle colors of step drafts.

```
  source        copy 1        copy 2
  [slot]──▶     [slot]        [slot]     ●─▷        linear: Spacing arrow
           Spacing 10 mm                Count 3     on copy 1, Count knob
                                                    half a spacing past
                                                    the last copy
```

- Anchor: for a linear pattern the center of the box around the source
  curves' points, for a circular one the source point farthest from the
  center, so a source centered on the center still shows its turn. Every
  handle is placed from where the pattern puts the anchor.
- Linear, per direction: a `Spacing` arrow at the anchor's first copy,
  pointing along the direction (backward while the spacing is negative), and
  a `Count` knob with a short arrow half a spacing past the last copy, and
  at least a few pixels past the Spacing arrow's head on screen, so the two
  never overlap at count 2 or when zoomed out. The
  second direction has its own `Spacing 2` arrow and `Count 2` knob, placed
  from the source along that direction.
- Circular: an `Angle` knob on the circle through the anchor about the
  center, with a thin arc from the anchor to it. With In total it sits at
  the end of the angle, with Per copy on the first copy. A `Count` knob with a
  short arrow along the turn sits half a step past the last copy. No handles
  while every source point lies on the center.
- Dragging follows the drag handle rules of step drafts: the arrow drags the
  spacing along its direction and snaps to the round length steps by travel
  and zoom, passing through zero to the other sign (a spacing is never 0).
  The angle knob turns on its circle and snaps to 15, 5 or 1 degree by the
  circle's size on screen, up to 360 degrees either way. Shift drags both
  freely. A count knob adds one instance per spacing (per step of the
  circle) the cursor travels past where it was grabbed, always in whole
  numbers, Shift too. A drag past 2 or past the 500 instance cap (the other
  direction's count included) holds the count at that end. One move adds at
  most 10 instances, and once the sketch's shaded regions took longer than
  0.1 s to find (many overlapping copies), the drag adds none while it
  still removes them. The time is that of the last regions found, so moves
  before a slow search ends still add. A typed count has neither limit.
- Every drag change previews like typing into the dialog: the copies move,
  appear and go at once, and the value's field shows the dragged number. A
  dragged value replaces an expression the field held. Esc during a drag,
  or a lost or second finger, puts the pattern back as the drag found it.
  Accept still leaves one
  undo step, Cancel drops what the handles changed too.
- Every handle has a value box beside its tip with the field's label, value
  and unit ("Spacing 10 mm", "Count 3", "Angle 360°"). A click types into it
  like into its dialog field (expressions and parameters work), Enter or a
  press outside keeps what was typed, Esc puts back what it held before.
  While its value takes typing (the dialog's first number, Count) the box
  is outlined and a digit typed where no field takes it types into the box,
  like the Offset's box (`crates/part-workspace/src/pattern_boxes.rs` draws both). A box keeps
  clear of the panels, of the handles' knobs and of the boxes placed before
  it, taking the other side of its handle where that is clear. It hides
  while its handle's tip lies outside the view or under a panel, or no spot
  beside the tip is clear, so boxes never stack, cover a knob or take the
  dialog's clicks. The box being typed into stays, at the edge of the view
  once its handle left it.
- A dragged handle keeps the shape it was grabbed in, so it follows the
  cursor even where the step of a Total spread or the room past the Spacing
  arrow changes with the count. It and its box show the value the dialog
  holds, so a count held at the cap shows the count it keeps.
- Handles take presses before sketch points and curves, so a drag starting
  on one never drags geometry under it, and a press held in place on one
  never starts a selection box. A press and release in place on a handle is
  a plain click.

Stored: nothing new. The handles and boxes are view state, what they change
is the dialog's pattern as typing changes it.

Fusion choices: the spacing arrow on the first copy and the angle knob at
the end of the spread follow Fusion's pattern manipulators. The count knob
is not taken from Fusion: it sits half a step past the last copy, where it
clears the copies and, for a full circle, the angle knob on the source. With
a full circle the angle knob sits on the source like Fusion's, and takes
presses there before the source's own points.

Left out: framing the scene when a typed value reaches under a panel, and
handles on a selected pattern outside its dialog.

## 6. Projected edges as sources

A projected edge is a source of every pattern, alone, in a
chain, in a region or in a box, together with drawn curves or without them.
Its copies stay linked: when the model under the projection changes, the
projection moves and the copies follow.

- When copies exist: the stored sketch names the edge, never where it lies,
  so it holds no copies of a projected source. The walk makes them once it
  resolved the edge (`Sketch::place_on_projections`), and so does the
  sketch shown while editing (`Sketch::with_projections`). The stored
  sketch still knows their ids (`Sketch::pattern_copies`), so constraints,
  regions and later steps that name a copy are kept.
- Ids: the copies of a projection's ends derive from the points that
  projection would have of its own (`projected_point_ids`), also where it
  shares a corner's point with another projection
  (`ProjectedPoints::copy_points`). Which projection puts a shared corner there
  changes as edges and corners are projected or deleted, the ids of the
  copies do not. The copy of the curve derives from the stored projection.
  So the names of faces, edges and regions built from the copies last as
  long as the projection and the pattern do. Projecting the same edge again
  after deleting it makes new ids, like drawing a curve again.
- A lost projection (its step deleted, suppressed or rolled back, or its
  edge gone) fails the sketch as before ("A projected edge or point is no
  longer in the model. ..."), and its copies are missing with it, while the
  pattern, its other copies and the constraints on the missing ones stay
  stored. In an offset the two neighbors of a missing copy also lose the
  corner they shared with it and end open there. Once the edge is back so
  are they, under the same ids. "Delete lost projections"
  removes the source with its copies and their constraints, and the
  pattern when it copied nothing else.
- Edges of other kinds: an edge that becomes an ellipse, an elliptical arc or
  a spline on the sketch plane is copied by Mirror, Linear and Circular as the same curve in
  its new place, and Offset takes it like a drawn one
  (`sketch-offset.md`). An edge seen end on has no copy.
- Constraints and dimensions: a copy of a projection stands as fixed as the
  projection. Drawn geometry can be constrained to it and dimensioned from
  it and follows it, a drag of it moves nothing, a dimension between two
  such copies is added driven, and a constraint that would have to move the
  projection is refused like one on the projection itself.
- One curve over another: a drawn curve along all of a projected edge
  stands for it in clicks, boxes, chains and regions, and of two
  projections of one edge the first does (`Sketch::covering`), so a chain
  never branches between them.
- Construction: a projection made construction makes its copies
  construction.
- Files: nothing stored is new, but a build from before this drops
  projected sources from a pattern it loads. The Part module's version went
  up with it, so such a build refuses the file instead
  (`docs/specs/saved-format.md` section 2).

## Out of scope

- Suppressing single instances, and dissolving a pattern into plain geometry.
- Patterns of copies (nesting) and copies as sources. The derived ids would
  support it later by reconciling patterns in list order.
- Points alone and the axes as sources.
- Pattern values as dimensions in the sketch (they drag through the
  dialog's handles, section 5).
- Hole centers following a count: holes store positions, not references.

## Acceptance criteria

1. Rectangle and a slot (two lines, two arcs) on a plate rectangle. `msg
   spattern:linear`, picks the slot, `msg value:count=4`, `msg
   value:spacing=15`, accept: `dump` shows 3 copies, the DOF line is
   unchanged from before the pattern.
2. Extrude with Subtract, the four slot regions picked: four slots cut. Edit
   the sketch, set count 6: the cut has six slots. Set count 3: three slots,
   no error. Drag a source slot point: every slot moves.
3. Mirror a half profile across the Y axis, add a distance from a copy point
   to the origin: the source moves to match, the sketch can reach Fully
   defined.
4. Circular pattern of a circle about the origin, count 8, extruded as a cut:
   eight holes. A parameter `n` as the count, changed to 6 in the Parameters
   panel: six holes.
5. Delete the pattern: copies and the constraints on them go, sources stay.
   `msg undo` restores everything.
6. Saving and reopening keeps patterns and copy ids (`dump` before and after).
7. Two circles picked into one linear pattern of count 4: `dump` shows 6
   copies. A click inside a rectangle while Curves picks fills it with the
   rectangle's four lines, a second click empties it. A click inside a
   projected face with nothing drawn in it fills it with the face's
   projected edges the same way.
8. `msg editpat:<n>` on a circular pattern shows "Circular" without the Type
   segment, and `msg spattern:linear` leaves it circular.

9. A linear pattern of a circle, count 3, spacing 10 mm along the X axis:
   dragging the Spacing arrow 50 px right (at a zoom where 10 mm spans
   100 px) shows spacing 15 mm and the copies follow. Dragging the Count
   knob one spacing further shows count 4, Esc during that drag puts count
   3 back. Accept, `msg undo` once: no pattern.
10. A circular pattern of a circle about the origin: the Angle knob dragged
   a quarter turn back from 360 reads 270°, the Count knob turned one step
   on adds one copy. A click on the Count box, `5`, Enter: five instances.
11. A hexagon of radius 10 around (20, 10) mirrored about the line x = 0:
   a click on one side fills `Curves` with "Polygon 1", accept: 6 copied
   lines, each 10 mm long, at the mirrored corners. `msg editpoly:0`,
   `msg value:sides=8`, accept: 8 copied lines. An Extrude of the mirrored
   region, then a side count of 5: the Extrude builds the pentagon.
   Dragging a corner of the original or of the copy moves both in every
   frame of the drag.
12. The same hexagon mirrored about its own side 0: 5 copied lines. 8
   sides: 7 copied lines of a regular octagon. Mirrored about side 5
   instead, 5 sides: the dialog and then a notice say "Changing to 5 sides removes
   Mirror 1 because its mirror line disappears.", and `msg undo`
   brings back 6 sides and the mirror.

## Decisions

Open for review:
1. Dependent points instead of transform constraints (top of this spec).
2. One dialog with a `Type` segment, matching the `Pattern` step, instead of
   three separate dialogs.
3. `AngleSpread::Total` below 360° puts the last copy at the end of the angle
   (Fusion), as the `Pattern` step now does.
4. Following counts through `RegionRef::pattern` (section 3). Dropping it
   keeps references to surviving copies working but needs new copies picked
   by hand, as in Fusion.
5. The second linear direction: it costs the solver nothing, the dialog two
   more fields. It can be cut without changing the format of the rest.
6. A region pick takes the curves of its holes too, since Fusion's profile
   pick selects every curve of the profile. Picking only the outer loop
   would need a second gesture for the holes.
