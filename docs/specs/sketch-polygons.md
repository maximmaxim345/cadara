# Sketch polygons: regular polygons that stay editable

Scope: the Polygon drawing tool, the polygon a sketch stores and the lines,
corners and construction circle it owns, how they take part in solving,
editing the side count afterwards, and taking control of the geometry.

Builds on: drawing tool variants (sketch.md section 8), sketch patterns and
their owned copies (sketch-patterns.md), dependent solver points.

## What the user does

1. Presses the Polygon split button in the Draw group. Its `▾` lists
   `Inscribed polygon` (the default) and `Circumscribed polygon`, like
   Fusion 360.
2. Clicks the center, then a second point. Inscribed: the second click is
   a corner. Circumscribed: it is the middle of a side. The preview shows
   the whole polygon and its construction circle under the cursor.
3. While the polygon follows the cursor it shows two value pills, like
   the center circle (sketch.md section 9): the construction circle's
   diameter and `Sides 6`, without a unit, as Fusion shows both. A digit
   nothing takes types into the diameter, Tab moves typing to Sides, and
   the rules of section 9 hold: a typed size holds, Enter or a click
   places the polygon, Esc puts typed values back to live, and a size at
   0 or text Sides doesn't take (a whole number from 3 to 100) places
   nothing. A typed diameter holds the size, so the second click snaps
   nothing, and becomes a driving Diameter on the circle in the same undo
   step. A typed side count only sets the count and leaves the second click
   snapping.
4. The polygon is placed as one undo step and the tool hands back to
   Select, like every other variant. Its side count becomes the next
   polygon's (6 at first), remembered per user in the library state
   (`PartSession::polygon_sides`).

Afterwards:
- Its sides draw, pick, snap and take constraints and dimensions like drawn
  lines, its corners like points. A side within 2 px of a click takes it
  over the polygon's own circle, so the sides of a small circumscribed
  polygon pick where they lie on the circle. Its construction circle (through the
  corners, or touching the sides at their middles) takes a Diameter or
  Radius dimension, which sizes the polygon. A Horizontal or an Angle on a
  side turns it. Dragging a corner, a side or the center moves, turns or
  sizes the whole polygon through the solver, and it always stays regular.
  A corner drag moves a free center half as far as the corner, so an even
  polygon keeps its opposite corner in place. A drag of the circle's rim
  keeps the center where it is and sizes and turns the polygon about it,
  like a circle's rim drag.
- A double-click on a side, a corner or the circle (Select tool) opens the
  Polygon dialog in place of the Sketch dialog, and so does `Edit polygon`,
  the first tile of the suggestion bar while the selection holds geometry
  of one polygon:

```
┌ Polygon 1 ───────────────────────┐
│ Sides                     [ 6  ] │
│ On the circle                    │
│ [Corners|Sides]                  │
│ [ Take control ]                 │
│ Set the values, then Accept.     │
├────────────────┬─────────────────┤
│    Cancel      │     Accept      │
└────────────────┴─────────────────┘
```

  On the circle says what of the polygon lies on its construction circle:
  Corners for an inscribed polygon, Sides for a circumscribed one. Sides
  has no unit, since its label says what it counts.
  Sides and On the circle preview live, Accept keeps them as one undo step, Cancel
  and Esc on an unchanged dialog put everything back. Sides takes typing as
  the dialog opens, like a step dialog's first number: a digit nothing
  takes replaces it, Enter keeps the typed count, Enter with nothing typed
  accepts, Esc puts back the count from before typing. Changing Sides
  keeps the center, the size, the first corner and the constraints on the
  sides and corners that remain, turning the polygon where a constraint
  on a remaining side asks for it rather than resizing it. Constraints on
  sides or corners that go away go with them, and while the dialog would
  drop some, a warning names them ("4 sides removes Horizontal 1 with the
  sides it drops."), as it does for patterns, other polygons and drawn
  curves. Accept and Take control show the same words as a notice.
  Switching On the circle keeps the corners and moves the circle
  in or out.
- `Take control` (Fusion has no name for it) turns the
  polygon into plain lines, points and construction circles with Fusion's
  constraints (below), as one undo step with whatever the dialog changed,
  and closes the dialog. From then on it edits like any drawn geometry and
  its side count is fixed.
- Delete with any side, corner or the circle selected deletes the whole
  polygon (its center too when the polygon made it), like Delete on a
  pattern, and a notice says so ("Deleted Polygon 1 whole. Take control in
  its dialog first to delete single sides."). Construction on the circle and Anchor skip its geometry.
  Construction on a side toggles that side. Trim and Extend skip it too,
  and a click on it says so ("Polygon 1 keeps its sides whole.
  Double-click it and Take control to trim them.").
- Steps reading the sketch follow a side count change: a picked region
  bounded by one polygon's sides stays picked under the same polygon
  (`Sketch::following_polygon`), also inside a Mirror, Linear or Circular
  copy of it, so an extrude grows or loses faces with the sides and never
  warns. A fillet or chamfer on an edge of a corner
  that remains keeps it. One on a corner that went away warns that the pick
  was repaired from its position, with Pick again, and never builds on a
  wrong edge silently.

## 1. Data model (`modeling-module`)

`Sketch` gains `polygons: Vec<(Uuid, SketchPolygon)>`.

```rust
pub struct SketchPolygon {
    /// Any point: drawn, the origin, a projected one, or the polygon's own.
    pub center: Uuid,
    /// 3 to 100.
    pub sides: u32,
    pub fit: PolygonFit,
}

pub enum PolygonFit {
    /// The circle runs through the corners.
    Inscribed,
    /// The circle touches the middle of every side.
    Circumscribed,
}
```

Owned geometry, with ids derived from the polygon's id like pattern copies
(`polygon_part(polygon, part)`), so sides that survive a side count change
keep their ids, and with them the constraints, dimensions and the extrude
faces and edges named after them:
- corner `k` (0 to `sides - 1`), side `k` from corner `k` to corner `k + 1`
  (the last one back to corner 0, counterclockwise), the construction
  circle around `center`, and the center point when the tool made one
  (drawn on empty space or on a fixed point, the origin included, which it
  then sits on with a Coincident, like a circle's center). A center click
  on a free stored point uses that point.
- Corner 0 and an owned center are plain stored points the solver moves.
  Every other corner is stored with the position the polygon gives it.

New changes: `SetPolygon { id, polygon }` adds or replaces one (the tool
first adds corner 0 and its own center), `DeletePolygon { id }` deletes it
and everything it owns, `BreakPolygon { id }` drops the polygon and keeps
its geometry as plain geometry. Take control stores `BreakPolygon`
followed by the plain `AddEntity`, `SetConstruction` and `AddConstraint`
changes of section 3 in one undo step
(`Sketch::take_control_changes`), so `BreakPolygon` itself adds nothing.
Undo names: "Polygon", "Del polygon", "Take control".

`polygons` reads as empty when a saved sketch has none, and a polygon whose
side count lies outside 3 to 100 reads as plain geometry. A `SetPolygon`
with such a count changes nothing.

One invariant, kept in `Sketch::apply_change` after every change: the
stored geometry of each polygon is exactly what it generates, placed from
its center and corner 0. A polygon whose center is gone is deleted with its
geometry. One exception: a change that drops the pattern copy a polygon is
centered on takes only its center and circle, and the next change that adds
or removes geometry takes the rest. Saved projects replay that way, so an
edit writes the `DeletePolygon` itself, in the same undo step
(`sketch_commit::with_lost_polygons`). Edits aimed at its geometry (`DeletePoint`, `DeleteEntity`,
`SetEntity`, `SetPointFixed`, `MovePoint` of a corner after the first,
Construction on the circle) are ignored.

## 2. Solving

Like pattern copies, the corners after the first are dependent solver
points: corner `k` is corner 0 turned `k * 360° / sides` about the center.
The circle keeps its radius variable, tied by one internal equation the
sketch doesn't store: Inscribed puts corner 0 on it, Circumscribed makes
side 0 tangent to it. So a polygon on a new center has 4 degrees of
freedom, center, size and turn, as in Fusion, and it can never become
irregular. Solves leave the dependent corners out of the changes they
commit, the walk places them after writing a solve back.

An edit with a `SetPolygon` solves with every polygon's circle radius held
(`sketch_solve::polygon_moves`), falling back to the plain solve when that
does not converge, since the nearest solution to a constraint that now
asks for another turn can lie at the center.

## 3. Take control: the constraints Fusion stores

- Every side after the first Equal to side 0.
- Every corner Point on curve of a construction circle through the corners:
  the polygon's circle when Inscribed. Circumscribed adds that outer circle
  around the same center and keeps its own circle Tangent to side 0.
- The center stays the circles' center point, so they share it.

This keeps the shape regular with 4 degrees of freedom, as before. Fusion
puts every side Tangent to the circle for a circumscribed polygon, which
with an even side count still lets it turn into a rhombus-like shape. The
outer circle avoids that, at the cost of one more construction circle.

## 4. UI (`cadara`, `modeling-workspace`)

- Draw group: Polygon after Slot, a split button with the two variants
  (`crates/part-workspace/src/draw_tools.rs`), remembered per user like the others. No key.
  The Phone tool strip and the tool gallery show it after Slot too.
- The live sizes are `Diameter` and `Sides` (`size_names`), and Sides
  reads typed text like the dialog's Sides field.
- `next_click`: "Click a corner" or "Click the middle of a side".
- Inference: the center click snaps like the center of a circle (onto a
  point it uses that point). The corner click of an inscribed polygon snaps
  like a circle's rim click (Point on curve or Coincident on corner 0), the
  side click of a circumscribed one only snaps its position. A typed
  diameter turns snapping off for that click, a typed side count doesn't.
- A point drag never snaps onto the dragged polygon's own geometry.
- `dump` lists the polygons with their center, sides and fit.

Debug driver: `msg tool:polygon` and `msg tool:polygon-out` arm the
variants, `msg drawsize:0` and `msg drawsize:1` type into the diameter
and Sides pills while drawing, `msg value:sides=<n>` types into the Sides
field of the open Polygon dialog, `msg editpoly:<n>` opens the dialog
of polygon `n` (from 0), `msg polyfit:<in|out>` sets Fit, `msg polycontrol` takes control, `msg accept` and `msg cancel` close it
like the pattern dialog.

## Out of scope

- A parameter or expression as the side count.
- A Polygon dialog for the copies of a polygon. They follow the
  original and edit through it or the pattern.
- Moving the center to another point from the dialog.
- A constraint glyph plate for the polygon (its sides show it).

## Acceptance criteria

1. `msg tool:polygon`, click the origin, then (20, 0): `dump` shows 6
   lines, 7 points (the corners and the polygon's center on the origin),
   one construction circle of radius 20 and one polygon.
   The DOF line reads 2 (size and turn, the center is the origin).
2. A Diameter of 50 on the circle and a Horizontal on a side: the sketch
   is fully defined and the corners lie 25 from the origin.
3. `msg editpoly:0`, `msg value:sides=8`, `msg accept`: 8 sides, the
   Diameter and the Horizontal are kept, still fully defined. `msg undo`
   puts 6 back.
4. Extrude the polygon region, then change the side count: the extrude
   still builds with the new side count, without a warning.
5. `msg polycontrol`: no polygon left, the 8 lines carry Equal and Point
   on curve constraints and the DOF line is unchanged. Deleting a line
   now deletes only that line.
6. A circumscribed hexagon clicked at (0, 10) from the origin has a side
   through (0, 10) and its circle radius is 10.
7. Saving and reopening keeps the polygon and its ids (`dump` before and
   after).
8. A hexagon mirrored, patterned or turned about a point copies as a
   hexagon that follows a side count change of the original
   (`docs/specs/sketch-patterns.md` criterion 11).

## Decisions

Open for review:
1. A polygon owns its geometry like a pattern owns its copies, instead of
   Fusion's plain lines, so the side count stays editable.
2. Dependent corners and an internal circle equation, so it stays regular
   and adds nothing to the constraint list until Take control.
3. The outer circle on Take control of a circumscribed polygon (section 3).
4. Delete on any part deletes the whole polygon, instead of refusing.
5. The next polygon takes the side count of the last one placed,
   remembered per user like the drawing tool variants, as Fusion keeps it.
6. Polygon is a split button of its own after Slot, not a variant of
   Circle or Rect, since Fusion has its own Polygon dropdown and the
   inscribed and circumscribed kinds are its variants.
7. Take control stores plain changes after `BreakPolygon`, so the saved
   meaning of `BreakPolygon` stays as small as possible.
8. A side count change keeps the polygon's size and turns it.
9. Mirror, Linear and Circular copy a polygon picked as curves as its
   sides, corners, circle and center, so the copy stays regular and
   follows a side count change, and the polygon keeps its dialog
   (owner, 2026-12-19), instead of refusing until Take control.
