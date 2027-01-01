# Sketch fillets and chamfers

Scope: rounding (Fillet) and cutting (Chamfer) sketch corners: the tools and
their dialog, what is stored, how the corner's constraints survive, deleting a
fillet as one unit and taking control of it.

Builds on: sketch drafts and their undo checkpoints, the constraint glyphs and
selection rules (sketch.md), the pattern dialog and its live preview
(sketch-patterns.md), polygons (sketch-polygons.md), offsets
(sketch-offset.md), dimensions with expressions and parameters.

## What the user does

1. In sketch mode, `Fillet` or `Chamfer` in the Modify group opens its dialog
   in place of the Sketch dialog, like the pattern dialog, and ends the active
   drawing tool. While a pattern, offset or polygon dialog is open both are
   greyed with "Press Accept or Cancel in the open dialog first", and while
   the fillet dialog is open so are Mirror, Linear, Circular, Offset and the
   tools the pattern dialog greys (sketch-patterns.md).
2. Clicking a corner point, or the two curves meeting there, adds the corner.
   A second click on a picked corner removes it. Any number of corners can
   be picked, a rectangle's four corners in one go.
3. The dialog's number fields set the size, shared by every picked corner:
   - Fillet: `Radius` (default 2 mm).
   - Chamfer: a `Type` segment `Equal | Two sizes | Size + angle` like Fusion's Equal
     distance, Two distances and Distance and angle, with `Distance`
     (default 2 mm), `Distance 2` (default 2 mm) or `Angle` (default 45°).
     The angle must be greater than 0° and less than 180°.
     `Distance` runs along the side nearer the sketch's X axis
     (`Sketch::corner_at`), of two equally near the one running up, and the angle is measured from that
     side, so around a rectangle every corner takes `Distance` along its
     horizontal side. `Flip` swaps the sides at every corner.
   - Pressing Chamfer while a new fillet's dialog is open turns it into a
     chamfer, and Fillet the other way, keeping the corners, with
     `Distance` taking the `Radius` (or `Radius` the `Distance`).
4. Every change previews in the sketch at once: the corners turn into arcs
   (or lines) with their dimension pills. Accept leaves one undo step
   ("Fillet", "Chamfer"), Cancel leaves none. Esc stops picking first
   once a corner is picked.
   The first number (`Radius`, or a chamfer's `Distance`) takes typing as
   soon as the dialog opens, also while it picks, outlined in `ACCENT` like
   a step dialog's first number: a digit, `.` or `-` replaces it, Enter
   keeps the typed value, Enter with nothing typed accepts, Tab moves
   typing to the next number and Esc puts the number back
   (`PartWorkspace::type_fillet`).
5. Corners selected before pressing the tool fill the dialog: a selected
   corner point, and every corner two selected curves share, so a selected
   rectangle fills its four corners.

```
┌ Fillet 1 ─────────────────────────┐   ┌ Chamfer 1 ────────────────────────┐
│ Pick corners or the two curves.   │   │ Type    [Equal|Two|Angle]         │
│ Corners  [ 4 corners          ✕ ] │   │ Corners  [ Corner of Line 1 …  ✕ ]│
│ Radius   [ 2 mm                 ] │   │ Distance [ 2 mm         ] [Flip]  │
├─────────────────┬─────────────────┤   │ Angle    [ 45 °                 ] │
│     Cancel      │     Accept      │   ├─────────────────┬─────────────────┤
└─────────────────┴─────────────────┘   │     Cancel      │     Accept      │
                                        └─────────────────┴─────────────────┘
```

Accept is disabled until a corner is picked, while a number is invalid,
while the size does not fit, or while the preview leaves a sketch unsolved
that solved before it ("This conflicts with the sketch's constraints. Change
or remove a conflicting constraint first."). A sketch that
did not solve before the preview does not block Accept. Once a corner is
picked the prompt says why, also while the dialog picks. The check solves
once per sketch and dialog state.

## Corners

A corner is a sketch point where exactly two curves end: lines or arcs, also
when their ends are two points held together by Coincident. When more end
there, construction curves don't count, like Fusion, so a center rectangle's
diagonals stay on the sharp corner point, which stays when a diagonal is
deleted. Fillets take two
lines, a line and an arc, or two arcs. Chamfers take two lines.

Refused, with the prompt blinking and saying why:
- Fewer than two curves end there, or more than two besides construction
  curves ("More than two curves end here.").
- The curves meet tangent ("These curves meet tangent, there is no corner").
- A projected edge or a curve a pattern or an offset copies.
- A copy a pattern or an offset owns, naming it (`CornerError::Pattern`, "Offset 1 owns this
  corner. Fillet or chamfer the curves before offsetting them.", "...
  before patterning them", "... before mirroring them"). Projected edges take no fillet
  either, so for their copies (`CornerError::ProjectedPattern`) it reads "Offset 1 owns this
  corner of projected edges. Extrude the sketch, then fillet or chamfer the edge."
- A curve or point another fillet or chamfer owns ("Fillet 1 owns this
  corner. Delete it or take control of it first.").
- A polygon's corner, like Trim and Extend on its sides ("Polygon 1 keeps
  its corners. Double-click it and Take control to change them.",
  `CornerError::Polygon`).
- An arc in a chamfer's corner ("Chamfers take two lines."), at the pick,
  and in the prompt for corners picked before Fillet switched to Chamfer.
- A size that does not fit: a tangent point past the far end of its curve,
  also past the next corner's tangent point on the same line ("The radius is
  too large for Line 3.").

## What it stores (`modeling-module`)

`Sketch` gains `fillets: Vec<(Uuid, SketchFillet)>`:

```rust
pub struct SketchFillet {
    pub shape: CornerShape,
    pub corners: Vec<FilletCorner>,
}
pub enum CornerShape { Fillet, Chamfer(ChamferKind) }
pub enum ChamferKind { Equal, TwoDistances, DistanceAngle }
pub struct FilletCorner {
    /// The point where the curves met, kept as the virtual sharp.
    pub sharp: Uuid,
    /// Each trimmed curve, with the end it had at the corner and the end it has now.
    pub sides: [FilletSide; 2],
    /// The arc or chamfer line between the new ends.
    pub curve: Uuid,
    /// Constraints the corner added.
    pub constraints: Vec<Uuid>,
}
pub struct FilletSide { pub curve: Uuid, pub was: Uuid, pub end: Uuid }
```

The geometry is ordinary: the arc (or line), its center and the two new ends
are stored points and entities, and the corner's constraints are stored
constraints, so solving, picking, snapping, dragging, profiles and
dimensions treat them like drawn geometry. The fillet only records what it
owns. Its size lives in its dimensions, not in the record, so the dimension
pill and the dialog edit the same value, and both take expressions.

What one corner adds:
- Fillet: an arc from one new end to the other, Tangent to both curves, and
  the old corner point held on both curves (Point on curve, measured to the
  infinite line or the full circle). The first corner's arc carries the
  Radius dimension, every other corner's arc is Equal to it, like Fusion.
- Chamfer: a line between the new ends and the old corner held on both
  lines. The first corner carries Distance from the corner point to the
  first new end, then:
  - Equal: the second end at the same distance (`EqualDistance`, below).
  - Two distances: a second Distance dimension.
  - Distance and angle: an Angle dimension between the first line and the
    chamfer line.
  Other corners hold their distances Equal distance to the first corner's.
  An Angle chamfer's other corners carry their own Angle dimension, set to
  the same value, since there is no equal angle constraint. Each of those
  angles is its own value, so editing one corner's angle pill makes the
  corners differ, and the dialog's Angle sets them all again.

`SketchConstraint` gains `EqualDistance { a: [Uuid; 2], b: [Uuid; 2] }`: the
distance between the points of `a` equals that of `b`, solved like Equal
length. No tool creates it on its own.

Changes:
- `SetFillet { id, fillet }` records the fillet after the plain changes that
  build or change it, replacing a stored record of `id`. It changes no
  geometry itself. Undo names "Fillet" and "Chamfer".
- `DeleteFillet { id }` drops the record and puts every corner back, last
  corner first, as the plain changes of "Putting a corner back" below
  would. Undo name "Del fillet".
- `ReleaseFillet { id }` drops the record and keeps the geometry and
  constraints as plain ones. A corner point nothing else references
  than its two Point on curve constraints goes with them. Undo name "Take
  control".

The sketch keeps one invariant after every change (`reconcile_fillets`): a recorded corner whose
corner point, curve or one of its trimmed curves is gone, or whose trimmed
curve no longer ends at its new end, is dropped from its fillet (its
geometry stays plain), and a fillet without corners is dropped. A dropped
corner's point, or both points of a corner held together by Coincident,
goes when nothing but its own constraints and the Equal
distance links of a chamfer use it, and those go with it, since the corner
they measure is gone. So deleting or trimming a trimmed line leaves the arc
or chamfer line and no stray point, like Fusion. When the first corner is dropped
and others stay, its Radius or Distance dimensions move onto the next corner,
keeping their ids, values and expressions, and that corner's Equal to the
dropped one becomes a plain constraint, so a released arc keeps its radius.
When Trim removes the first arc itself, the next arc takes its Radius and
the remaining Equal links before the old arc goes.

## Changing a stored fillet

Edit (`fillet_changes`) writes plain changes on the fillet's own parts and ends with
`SetFillet`, so the stored fillet changes in place and never goes away in
between. In order:

1. Each corner the dialog keeps, in the dialog's order, keeps its stored
   side order, which only Flip swaps, and the ids of its curve, its center
   and each trimmed curve's new end. Its points move to the new size
   (`MovePoint`), its arc swaps its ends when it turns the
   other way (`SetEntity`), and each constraint keeps the id of the stored
   one doing the same job: the corner point on a side, Tangent to a side,
   the size along side 1 or 2 (a fillet's radius is side 1), the angle. A
   constraint differing only in its number is changed by
   `SetConstraintValue`, one that changes otherwise (Equal becoming the
   first corner's Radius, Two distances becoming Angle) is replaced under
   the same id with its pill's spot, and stored constraints with no job any
   more are deleted. When the stored first corner is left out or no longer
   first, the new first corner's size dimensions take the ids of the old
   first corner's, so expressions bound to them stay bound.
   A fillet becoming a chamfer, as when a new corner is dragged before the
   dialog switches its kind, turns its arc into the chamfer line and
   deletes the arc's center with its constraints, unless another curve, a
   circular pattern or a polygon uses it. A chamfer becoming a fillet adds a
   center.
2. Each new corner is built with ids derived from the fillet and its
   corner point, moved on to another id while the sketch still holds one,
   so a corner left out and added again by a later Edit never joins a
   circle left on its old center.
3. `SetFillet` with the new record.
4. Each stored corner the dialog leaves out is put back.

Pressing the other one of Fillet and Chamfer changes a new fillet the same
way when the sketch was edited under its dialog (a side dragged, a dimension
moved), since its preview no longer undoes alone. A chamfer then gets its
arc's center (`AddPoint`), and a fillet loses it with its constraints, unless
another curve uses it. An arc saved without its center, as versions before
could write it, gets one with its next new radius.

So through a size change, a chamfer type change, Flip, and a corner added
or left out, every point, curve and constraint of a kept corner keeps its
id, and constraints, dimensions, patterns, offsets and later steps' picks on
them stay. Flip keeps each new end on its line, only the dimensions move to
the other side.

A size, type or Flip change keeps the curves of a region a later step
picked, so an Extrude follows it without a warning. A corner added or left
out changes the curves bounding the region, and the step warns that a
picked region changed, with Pick again and Looks right, like after any
change of a region's curves.

## Putting a corner back

Delete (`SketchChange::DeleteFillet`), and an Edit that leaves a corner
out, put it back the same way (`corner_removal`), never deleting another
curve:
1. Each trimmed curve ends at the corner point again.
2. The corner's own constraints go, then its arc or chamfer line, with the
   constraints on it.
3. A new end or the arc center another curve still uses (a circle drawn on
   the center) stays as a plain point with its constraints. A new end
   nothing uses hands its constraints to the corner point, keeping their
   ids, and the ones already on the corner point go with the end. A center
   nothing uses goes with its constraints.

A circular pattern turned about a center that goes is removed with its
copies. It and the user constraints and dimensions this removes are named in
a notice at the bottom, "Deleting Fillet 1 removed Circular pattern 1 and
Distance 12 mm" for Delete and "Fillet 1 removed ..." on Accept of an Edit
(`sketch.md`, What an edit takes along).

## Patterns and offsets

The arcs, chamfer lines and trimmed lines of a fillet are drawn curves to a
pattern, a mirror and an offset: an offset of a filleted rectangle takes its
lines and arcs as one closed chain, and its copies follow the fillet's arcs.
Since Edit keeps every id, the pattern or offset keeps its sources through
any Edit that keeps the corners, and follows the new size. A corner Edit
leaves out loses its arc, and with it the arc's copies. A new corner on a
curve a pattern or offset copies is refused like any corner of a copied
curve, and a corner of copies is refused naming the pattern or offset that
owns them: fillet or chamfer the curves first, then pattern or offset them.
Copies of projected edges meet in ends of their own, so there the corner is
where their ends lie together. Those sources take no fillet, so the edge of
the extruded body gets it.

## The corner's constraints

Decision: the corner point stays as a virtual sharp, like SolidWorks' kept
corner and Fusion's dimensions to the sharp. Constraints and dimensions on
the corner point keep pointing at it, and it is held on both curves where
they would meet, so a rectangle's width dimensioned corner to corner keeps
measuring the full width, a corner Coincident with the origin keeps the
rectangle there, and a fully defined sketch stays fully defined (the fillet
adds as much freedom as it takes). It draws as a point with thin dashed
lines to the new ends.

Constraints on the curves stay on the trimmed curves: Horizontal, Parallel,
Tangent and others mean the same. Equal length and Midpoint on a trimmed
line measure the trimmed line, which can move the sketch, as in Fusion.

A dimension or constraint whose solve leaves a trimmed line's or arc's new
end no longer between its other end and the corner point (a rectangle with
2 mm chamfers whose height is typed as 3, or a fillet radius on a line and
an arc typed so large that it runs past the arc's other end) is refused
like a collapse: "That would fold Line 2 back past Chamfer 1"
(`Collapse::Folded`). A parameter changing it is not refused, the profile
then warns that it crosses itself.

Rejected: moving the corner's constraints onto the new ends. A width would
then measure between tangent points and change with the radius.

## In the sketch

- A fillet is one glyph plate beside its first corner's curve, like a
  pattern: tooltip "Fillet 1: 4 corners". Its Tangent, Point on curve,
  Equal and Equal distance glyphs stay hidden while it exists, its
  dimensions show like all dimensions.
- Hovering the plate highlights its curves. Clicking it selects the fillet
  and shows `Edit`, `Take control` and `✕` beside it. `✕` or Delete deletes
  it.
- Deleted as a unit: Delete on the plate, on a fillet's arc or chamfer line,
  on its new ends or center, or on its corner point deletes the whole fillet
  and puts its corners back. Delete on its dimension is refused: "The radius
  belongs to Fillet 1. Delete it or take control of it." Deleting a trimmed
  curve releases its corner. When that was the fillet's last corner the
  notice says "Deleting Line 2 removed Fillet 1", and its arc stays as a
  plain curve.
- Edit reopens the dialog on the fillet's corners and value. Its preview
  changes the fillet in place (see "Changing a stored fillet"), so
  expressions on its dimensions stay bound. A selection of one fillet's arcs, lines or
  points offers `Edit fillet` (`Edit chamfer`) in the suggestion bar, like
  a polygon's `Edit polygon`, and a double-click (Select tool) on them
  opens the dialog the same way.
- Take control turns the fillet into the plain arcs or lines with their
  plain constraints: their glyphs show, each can be deleted alone. A
  corner point nothing else uses goes, and so do both points of a corner
  held together by Coincident. A circular pattern turned about that point
  goes with it, which a notice says.

## Debug driver

`msg sfillet:fillet|chamfer` opens the dialog, `msg sfcorner:<point index>`
toggles the corner at the sketch's n-th stored point, `msg sfcurve:<entity
index>` picks a curve like a click (two curves sharing an end toggle their
corner), `msg sfpick` clicks the Corners field, `msg
sfvalue:<radius|distance|distance2|angle>=<text>` types into a field, `msg
sfkind:<equal|two|angle>` sets the chamfer type, `msg sfflip`, `msg sfaccept`,
`msg sfcancel`. While the dialog is open `msg value:` and `msg flip` do the
same as `msg sfvalue:` and `msg sfflip`, and `msg accept` and `msg cancel`
close it like the pattern dialog's. `msg selfillet:<n>`, `msg editfillet:<n>`, `msg
releasefillet:<n>` and `msg delfillet:<n>` act on the sketch's n-th fillet.
`dump` lists the fillets and the open dialog.

## Out of scope

- Fillets on circles (no corner) and between a curve and a projected edge.
- Chamfers with an arc.
- A drag handle on the radius: the dimension pill and the dialog edit it.
- Corners where three or more curves that are not construction meet.
- Trim and Extend on a fillet's own arc keep working as on any arc and may
  release its corner.

## Acceptance criteria

1. A 40 x 20 rectangle with a width and a height dimension, fully defined.
   `msg sfillet:fillet`, its four corners, `msg sfvalue:radius=3`, accept:
   `dump` shows four arcs, one Radius dimension, three Equal radius
   constraints, and the sketch still Fully defined. The width dimension
   still reads 40.
2. Double-click the radius pill, type 5: all four arcs follow.
3. Select one arc, Delete: the four sharp corners come back with the width
   and height dimensions, `dump` shows no fillet and the rectangle Fully
   defined. `msg undo` brings the fillet back.
4. `msg releasefillet:0`: no fillet record, the arcs, their Tangent and
   Equal constraints stay and show glyphs. Deleting one arc now deletes only
   it.
5. A chamfer of type Angle on one corner, distance 4, angle 30°: the chamfer
   line leaves the first line at 30° (`dump`), Flip moves the distance and
   angle onto the other line.
6. A corner of a line and an arc: the fillet arc is tangent to both and the
   preview has no error.
7. A radius of 30 on the 40 x 20 rectangle: Accept greyed, the prompt names
   the line that is too short.
8. Saving and reopening keeps the fillet (`dump` before and after).
9. A circle drawn on a fillet arc's center survives Edit with a new radius,
   and Delete of the fillet keeps it and its center point.
10. A linear pattern and an offset of a filleted rectangle's lines and arcs
    keep their sources through Edit with a new radius, and their copies
    follow the new arcs.
11. A chamfer of type Two sizes on a rectangle's four corners puts `Distance`
    along the horizontal sides at every corner.

## Decisions (Fusion 360 unless noted)

1. The corner point stays as a virtual sharp holding the corner's
   constraints (SolidWorks keeps it the same way). Fusion's own behavior
   with dimensions to a filleted corner is not checked.
2. Several corners in one dialog are one fillet sharing one value, deleted
   and taken control of together: one Radius dimension and Equal on the
   other arcs, like Fusion's sketch fillet.
3. A fillet is a unit of the sketch (as requested, Fusion's sketch
   fillet is plain geometry). Take control gives Fusion's plain result.
4. Values live in dimensions, so the pill and the dialog stay one value and
   parameters work unchanged. A pattern-like value in the record was
   rejected: it would hide the radius from the sketch.
5. A new constraint `EqualDistance` for the equal distance chamfer and for
   shared chamfer distances. An Angle chamfer's other corners get their own
   angle dimension.
6. Fillet and Chamfer get no keys: F fits the view, and Fusion has none.
7. A fillet between two construction curves is construction.
