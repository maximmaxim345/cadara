# Sketch ellipses: ellipses and elliptical arcs

Scope: the Ellipse and Elliptical arc tools, their sizes and handles, what
constraints and tools take them, and the areas they bound.

Builds on: live sizes while drawing (`sketch.md` section 9), drags
(`drag-constrain.md`), sketch patterns (`sketch-patterns.md`) and splines
(`sketch-splines.md`).

## What the user does

1. Opens the `▾` of `Circle` and picks `Ellipse` or `Elliptical arc`. The
   button keeps the choice, as for every variant.
2. Clicks the center, then the end of an axis. A nearly level or upright axis
   becomes Horizontal or Vertical, as a line does.
3. Clicks how wide it is. Until then the ellipse follows the cursor half as
   wide as it is long.
4. An elliptical arc takes two more clicks, for its start and its end. Both
   land on the ellipse, on the curve or axis that crosses it near the cursor
   when there is one. The arc runs the way the cursor turned, like the Center
   arc.

While it follows the cursor two boxes show its sizes and take typing, like a
rectangle's. An ellipse shows its `Length` and `Width`, the whole way across.
An elliptical arc shows `Radius 1` and `Radius 2`, since the other half of it
isn't there. A typed value becomes a dimension. With the width typed before
the second click, that click finishes the ellipse.

Afterwards, with the Select tool:

- The ellipse is one curve with a point at its center and one at the end of
  the axis that was clicked. The other three axis ends show as dots while it
  is selected.
- Dragging the point, or the outline near an end of that axis, makes the
  ellipse longer or turns it. Dragging the outline nearer to the other axis
  makes it wider. Dragging the center moves all of it.
- The ends of an elliptical arc slide along it.
- Delete, construction, box select, Mirror, Linear and Circular take it like
  a circle. A region it bounds shades and extrudes like every other, and an
  elliptical arc works as path, guide and centerline of a Sweep.
- `Move` takes it whole, also when only its center is picked, and a scale
  scales both its radii (`sketch-transform.md`).

Constraints and dimensions:

- Its center, axis end and arc ends are points, so Coincident, Horizontal,
  Vertical and the rest take them. A construction line from the center to the
  axis end takes Parallel, Perpendicular and Angle for it.
- Coincident holds a point on it. Concentric takes it with a circle, an arc or
  another ellipse. Tangent takes it with a line. Fix holds its points and its
  size.
- `Dimension` gives the size along the clicked axis, and once that has one the
  size across. An ellipse is measured the whole way across, an elliptical arc
  by its radii. Both take formulas and parameters.

What the other tools say:

| The user tries | They read |
| --- | --- |
| Trim | "Trim can't cut an ellipse yet. Its regions still work: finish the sketch and pick only the area you need." |
| Extend | "Extend can't lengthen an elliptical arc yet. Drag its end instead." |
| Offset, or a chain with one | "Offset takes lines, arcs and circles. Ellipse 1 is left out." |
| sketch Fillet or Chamfer at an arc's end | "A corner with an elliptical arc can't be rounded here. Round the edge of the solid with Fillet." |
| Tangent with a circle, arc or spline | "Tangent on an ellipse needs a line" |
| Rib along an elliptical arc | "A rib can't follow a spline or an ellipse yet. Draw its edge with lines and arcs." |
| Equal | "Equal can't take an ellipse. Dimension its axes instead." |

Project makes an ellipse of a circle seen at a slant, and an elliptical arc of
a part of one. It is fixed like every projected curve. It offers its center and
the ends of a part, but no axis end: which end of the long axis is which
changes while the model turns, and a line on it would jump to the other side.
What crosses it is counted from where the model's own edge starts, so the
pieces keep their names then.

## What is saved

- `SketchEntity::Ellipse { center, major, minor }`: two points and the radius
  across. `major` is the end of the clicked axis, whichever of the two is
  longer, so an ellipse can grow from longer than wide to wider than long
  without its points changing roles.
- `SketchEntity::EllipticalArc { center, major, minor, start, end }`, the part
  counterclockwise from `start` to `end`. Both ends stay on the ellipse while
  the sketch solves.
- The radius across is what a circle's radius is: `SetCircleRadius` changes it
  and a `Radius` dimension holds it. The size along the axis is a `Distance`
  between the two points.

## How it is built

`crates/modeling-module/src/oval.rs` holds the geometry, with
`sketch_solver::math`, so that names and saved picks come out the same on every
platform. Crossings with every other curve come from `curve_crossings.rs`,
a piece between crossings is named like a piece of a circle (`naming.md`) and
areas are exact. Edges are exact ellipses in the kernel (`Edge::ellipse`), and
sides of an Extrude are the surfaces along them.

The solver holds points on an ellipse, a line against one and a line that leaves
it at an end of an arc smoothly with `Constraint::PointOnEllipse`,
`TangentLineEllipse` and `AlongEllipse`.

## Tests

- `crates/sketch-solver/tests/ellipses.rs`: the two constraints.
- `crates/occara/tests/ellipse_edge.rs`: the kernel's edges.
- `crates/modeling-module/tests/ellipses.rs`: areas, crossings, bodies with a
  Fillet, copies, moves, dimensions and what holds in the solver.
- `crates/modeling-workspace/tests/ellipse_tool.rs`: the tools, typed sizes,
  constraint picks and drags. `crates/cadara/tests/sketch_ellipses.rs`: all of
  it through the workspace.

## Out of scope

- Trim, Extend, Offset and Tangent with curves for now, and a sketch Fillet at
  the end of an elliptical arc.
