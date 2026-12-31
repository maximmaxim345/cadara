# Sketch offset: live offset copies of sketch curves

Scope: the Offset tool of the sketch toolbar, its dialog, drag handle and
value box, how offset copies are computed and solved, what happens when a
distance is too large, the dimension an offset shows afterwards, and the
saved data.

Builds on: sketch patterns (sketch-patterns.md). An offset is a fourth kind
of sketch pattern: it owns its copies, keeps them in line with their
sources, refuses edits aimed at them, and its copies are solver points
computed from their sources, so they add no freedom. Everything that
sketch-patterns.md says about copies (picking, snapping, constraining and
dimensioning them, dragging a copy moving its source, Delete and
Construction skipping them, region references following them) holds for
offset copies too.

## 1. What the user does

The sketch toolbar's Modify group gains `Offset` after `Extend`. It has no
key, since `O` switches the projection. It opens the Offset dialog in place
of the Sketch dialog, like the pattern dialog, and gives it back on Accept or
Cancel.

```
┌ Offset 1 ──────────────────────────┐
│ Pick the curves or regions to      │
│ offset.                            │
│ Curves    [ 4 selected         ✕ ] │
│ Distance  [ 5 mm        ]  [Flip]  │
├─────────────────┬──────────────────┤
│     Cancel      │      Accept      │
└─────────────────┴──────────────────┘
```

- `Curves` is active when the dialog opens, unless curves were selected
  before pressing Offset: those fill it.
- A click on a line, arc or any other open curve takes its chain: the curves
  joined end to end, corners included, up to an end shared by more than two curves or
  where the chain closes, like Fusion's Chain selection
  (`Sketch::connected_chain`). A click on a picked curve drops its chain. A
  circle, an ellipse and a closed spline are chains of their own.
- A click inside a closed region away from its curves takes every curve
  bounding it, its holes included, and a second click drops them, like the
  pattern dialog (`SketchPattern::toggle_region`). The strip between a
  curve and its copy keeps no curve picked, since regions are judged
  without the offset's own copies.
- A box (`docs/specs/ux-core.md` section 1.7) adds the curves it takes,
  each alone, and passes over those that would branch.
- Projected edges are picks like drawn curves, clicked, boxed, selected
  before or bounding a region, and a chain runs through drawn and projected
  curves alike (section 6).
- A text is no pick: a click on a letter says "Offset can't follow letters.
  Text 1 is left out."
- Copies of any pattern and the axes are invalid picks: the prompt blinks,
  and a click on a copy says why in a notice. So is a pick that leaves
  three picked curves sharing one end, since the offset could not tell how
  to join them there, and a curve that moves with the offset's own copies,
  with the notice "Curves can't move with the copies this pattern makes."
  for a click, a box and a region (`sketch-patterns.md` section 1). A chain
  leaves such curves out.
- A polygon's sides (`docs/specs/sketch-polygons.md`) are picks like any
  curves, unlike in the other patterns: a click on a side takes all of them,
  also where other curves meet its corners (a Mirror about one of its
  sides, a line drawn from a corner), and their copies are plain copies
  that follow the polygon.
- `Distance` (5 mm when the dialog opens) takes expressions and parameters.
  Positive moves a closed chain outward (away from what it encloses) and an
  open chain to the left of its first picked curve's direction, as the
  chains run when the curves are picked. The area inside a chain includes
  the area swept out by each arc, with its sign along the chain.
  Each curve keeps its side after that, so deleting a side of an offset
  rectangle leaves the other copies
  outside, and curves picked into a stored offset take their side while the
  ones it held keep theirs. `Flip` negates it, or the expression it reads,
  and so does typing a negative value, and the copies move with it before
  Accept.
- While the dialog is open, an arrow handle (`HandleTarget::SketchOffset`)
  sits on the middle of the copy of the top source curve (the one whose
  middle lies highest in the sketch, the leftmost of those level with it),
  pointing away from the source. Dragging it sets the distance with the
  snapping of every length handle, and pulled across the source it flips
  the side, and Esc during the drag puts back the distance it found. A
  value box beside the arrow's tip (`crates/part-workspace/src/pattern_boxes.rs`) shows
  `Distance 5 mm`, placed like every handle's value box: a click types into
  it, Enter or a press outside keeps the value, Esc puts the old one back.
  While Distance takes typing (the dialog's first number), the box is
  outlined and a digit typed where no field takes it types into the box.
- The copies show live as real geometry while picking, dragging, typing and
  flipping, also when the distance reads a parameter: the draft holds the
  typed expression from the first keystroke, as it holds the pattern, so
  every pattern number does the same (`PartWorkspace::write_pattern`).
  A copy of a spline, an ellipse or a projected curve is drawn anew for every
  step of a drag of its source (`sketch_mode::moved_copies`).
  Accept leaves one undo step in the sketch's history, Cancel and Esc behave
  as in the pattern dialog.

Editing: `Edit` beside the offset's selected glyph plate, `Edit offset` in
the suggestion bar, a double-click on a copy or a source, `msg editpat`, or a
click on the offset's dimension value reopens the dialog on the stored
offset. That value takes its spot with the sketch's dimension values
(`dimension_layout::layout`), so neither covers the other. The pattern buttons are greyed while an Offset dialog is open and
`Offset` while a pattern dialog is, since each dialog keeps its own kind.

## 2. The geometry

Each source curve gets one copy of the same kind:
- A line becomes a parallel line `distance` to its side.
- An arc becomes a concentric arc, its radius changed by `distance`, on the
  same center point (copies never copy centers).
- A circle becomes a concentric circle, outward for a positive distance.
- A spline, an ellipse or a projected edge of any other shape becomes a curve
  that lies `distance` straight across from every place of its source. It is no
  spline or ellipse itself, so it shows no arms and no points but its ends.

Where two curves of a chain meet:
- At a tangent join (directions within 1e-6 of each other) the copies meet
  where the shared normal crosses them, and stay tangent.
- At a corner the copies are trimmed or extended to where they meet: lines
  at the intersection of the two offset lines, an arc at the intersection of
  its offset circle with the other copy that lies closest to the corner. A
  spline or another free curve is cut short there, or runs on straight from its
  end. So does one that ends where it starts. A
  rectangle offsets into a rectangle with sharp corners, like Fusion, Onshape
  and SolidWorks.
- An open end of a chain moves straight along its curve's normal.

Too large a distance (decided, Fusion refuses the offset in these cases):
- An inward distance at or past the radius of an arc or circle (within
  1e-6 mm, above what solving leaves), one that turns a copy around (a line
  copy pointing against its source, an arc copy sweeping backward, as when
  a rectangle is offset inward past half its width), or one where two
  copies miss each other at a corner, leaving an end more than 1e-6 mm plus
  0.15 % of the distance off its own copy (the room a tangent join within
  1e-6 takes), cannot be accepted: the dialog's prompt says "The distance is too
  large for Line 3." naming the first such curve, also while Curves picks,
  and Accept is disabled.
- The same holds for a distance at or past the tightest radius a spline,
  ellipse or other free curve bends by, on the side it bends toward and between
  the ends its copy keeps. An ellipse 40 by 20 mm takes less than 5 mm inward.
- When a later change makes a stored offset too large (a radius dimension
  shrinking an arc below the distance), the copies stay and the sketch warns
  in its status block: "An offset turns a curve around or shrinks it to
  nothing, check its distance." A collapsed circle copy gets radius 0 and
  builds no region. While the offset's own dialog is open only its prompt
  says so.

Self-intersecting results that are not too large (a copy crossing another
chain, its source or other curves) are kept like Fusion keeps them. A closed
chain whose copy crosses itself shows the existing warning "The profile
crosses itself, check its dimensions."

## 3. Solving (`sketch-solver`, `sketch_solve`)

`System` gains three computed points and a computed scalar:

```rust
pub fn add_line_offset_point(&mut self, base: PointHandle, line: (PointHandle, PointHandle), distance: f64) -> PointHandle;
pub fn add_radial_offset_point(&mut self, base: PointHandle, center: PointHandle, delta: f64) -> PointHandle;
pub fn add_corner_point(&mut self, near: PointHandle, first: OffsetCurve, second: OffsetCurve) -> PointHandle;
pub fn add_offset_scalar(&mut self, base: ScalarHandle, delta: f64) -> ScalarHandle;
```

- A line offset point (`PointDef::LineOffset`) is `base` moved `distance`
  along the left normal of `line`, a radial one (`PointDef::RadialOffset`)
  `base` moved `delta` away from `center`.
- `OffsetCurve` is a line `(a, b)` moved `distance` to its left, or a circle
  about `center` through `through` with its radius changed by `delta`. A
  corner point (`PointDef::Corner`) is where the two meet, the intersection nearest the two
  offset positions of `near`. Lines that never meet and circles that miss
  each other give the closest point instead, which only a too large
  distance reaches.
- An offset scalar (`ScalarDef::Offset`) is `base + delta`: a copy arc's or circle's radius, so a
  radius dimension or a tangency on a copy drives the source's radius.
  `Determination::scalar` reports it pinned exactly when its base is.

- `OffsetCurve::Free` is the start or end of a curve the system works out from
  its points (`add_curve`), here one moved already. The corner is searched from
  that end, along the curve and on the straight line past it.
  `Contact::End` is that end itself, for one that joins no corner.

The moved curve is `moved_curve::MovedCurve` of the modeling module. The copy
an offset puts into the sketch is a `SketchEntity::Curve` of cubic pieces no
further than 0.00001 mm from it, made again with every change of its source, so
nothing of it is saved. A point or Tangent held on the copy is held on the
moved curve and moves the source. Cuts of a closed copy are named by the points
of its source, so the names stay while the distance changes.

How each copy point is computed (its chain, the side of every curve along
it, which joins are tangent and which are corners) is worked out once from
the stored sketch when it is translated, so a solve or a drag never switches
a join between kinds. Sources join where their ends lie within 1e-6 of each
other, by shared point or by position, so two copy points of one corner are
computed alike and stay on one spot without a constraint.

## 4. Stored data

```rust
pub enum PatternKind {
    // Mirror, Linear and Circular as before.
    /// Copies each source `distance` to its left, or to its right when listed in `right`.
    Offset { distance: f64, right: Vec<Uuid> },
}
```

- `right` holds the side of each curve, set by the dialog for the curves
  it picks (`SketchPattern::resolve_offset_sides`), so the side never
  depends on how the chains run later. No edit of a source moves its copy
  to the other side:
  - Trim keeps a line's or arc's id on the piece at its start, running the
    same way, and the piece it cuts off has no copy. A circle trimmed into
    an arc is added to `right` (`Sketch::offset_circle_to_arc`), since an
    arc runs counterclockwise and its right is the circle's outside.
  - Extend and point drags move ends along, a deleted source drops only its
    own copy, and Take control keeps a polygon's ids.
  - An offset holding every side of a polygon holds every side after its
    side count changes, the new sides on the side of side 0
    (`Sketch::follow_polygon_sides`). One holding some of its sides loses
    the copies of removed sides and leaves new ones out. Moving the polygon
    (its center, corner 0 or circle) places the copies again.
- Copies use the pattern ids: `copy_id(offset, source, 1)` for each curve
  and each end point (instance 1, like a mirror). Arc and circle centers are
  not copied, the copies point at the source centers.
- `PatternValue::Distance` (label "Distance", the range of `Spacing`: any
  length but 0) makes the distance an expression through
  `Input::SketchPattern`.
- `right` holds a projected circle too, since its copy grows outward to
  the right of an arc of it (section 6).
- Undo name "Offset". `SetPattern` and `DeletePattern` add, change and
  remove it like any pattern.

## 5. In the sketch after Accept

- The offset shows a dimension between the middle of its top source curve
  and its copy (`ruler::of_offset`): a dimension line with extension lines and the value (always
  positive, the side shows in the geometry, "fx: 5 mm" when an expression
  sets it), drawn like a dimension. A click
  on the value reopens the Offset dialog, where Fusion opens the offset
  dimension's value for typing.
- A glyph plate beside the first source like every pattern: hovering it
  highlights sources and copies, its tip reads "Offset 1: 5 mm of Line 1,
  Line 2", a click selects it with `Edit` and `✕`, Delete removes it and its
  copies, never the sources.
- The DOF line needs no change, since copies add no freedom.

## 6. Offsets of projected edges

What holds for projected sources of every pattern (when their copies exist,
their ids, lost edges, constraints on the copies) is in
`docs/specs/sketch-patterns.md` section 6. An offset adds:

- The copies follow the model: the walk resolves the projections, then
  works out the offset from where they lie, so a wall around a face keeps
  its distance when the face grows.
- A drawn curve joins a projected one like another drawn one, where their
  ends lie within 1e-6 of each other. A drawn curve held on a projected
  corner by a constraint only reaches the moved corner once the sketch is
  solved, so when the joins differ after that solve the walk solves once
  more with the new ones, and the copy stays closed. A drawn end that no
  constraint holds stays where it was drawn, and its copy ends open there,
  as its source does.
- Side: the model kernel chooses which way a projected line runs and may
  turn it around in a rebuild, so its place in `right` alone does not say
  its side. A projected line moves to the side the rest of its chain moves
  to: that of the first drawn curve or arc of the chain, whose direction is
  known (a projected arc always runs counterclockwise), else outward for a
  closed chain, else the side most of its lines are stored with, the first
  one's on a tie. A single projected line has no such neighbor, so its
  copy changes sides when the kernel turns it around, and Flip puts it
  back.
- A projected circle keeps its side when the model cuts it into an arc or
  completes the arc again.
- Extrude's default regions read an offset projected outline like a drawn
  one: an inward offset fills the wall between the two, an outward one the
  wall and the face inside it.

## Out of scope

- Round corners (Fusion's API offers them as an option). Sharp corners
  keep a rectangle a rectangle, which is what an offset wall needs.
- Offsetting points, texts or copies of patterns.
- Offsetting both sides at once, dissolving an offset into plain curves, and
  dragging the offset dimension's value to another spot.

## Acceptance criteria

1. A rectangle: `msg spattern:offset`, a click on one side takes all four,
   `msg value:distance=3`, Accept: `dump` shows "Offset 1 sources=4
   copies=4", the copy is a rectangle 6 mm larger each way with sharp
   corners, and the DOF line is unchanged.
2. `msg flip` (or `msg value:distance=-3`): the copy lies inside. Distance
   past half the rectangle's height: the prompt names the line and Accept is
   greyed.
3. Drag a source corner: the copy follows and stays 3 mm away. Add a width
   dimension to the copy: the source resizes to match.
4. A circle offset outward 2 mm, a radius dimension on the source: the copy's
   radius follows. A line chain of line, tangent arc, line offset to the
   arc's center side: the arc copy's radius shrinks by the distance and the
   joins stay tangent.
5. A parameter `t` as the distance, changed in the Parameters panel: the
   copies move. Delete the offset: copies and their constraints go, sources
   stay, `msg undo` restores everything.
6. Saving and reopening keeps the offset and its copy ids (`dump` before and
   after).
7. A sketch on the top face of a plate, the face clicked with Project, `msg
   spattern:offset`, a click on a projected edge or inside the face: "Offset
   1 sources=4 copies=4" and no notice. Extrude the ring between the face
   and its copy, then change the size of the plate's own sketch: the ring
   follows with no warning, for a positive and for a negative distance.

## Decisions

Open for review:
1. An offset is a kind of sketch pattern, so it reuses the ownership of
   copies, their ids, the solver's computed points and the glyph plate.
2. Sharp corners rather than round ones on convex corners (see Out of
   scope).
3. A click takes the connected chain, corners included, not the tangent
   chain the Sweep path takes: Fusion's Offset selects a whole rectangle
   from one side.
4. A too large distance is refused in the dialog and warned about later,
   rather than cutting away loops of the copy.
5. Positive is outward for closed chains, so the sign reads the same on
   every closed profile.
