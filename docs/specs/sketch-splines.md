# Sketch splines: smooth curves through points

Scope: the Spline drawing tool, shaping a spline by its points, the regions
it bounds, and what the other sketch tools say about it.

Builds on: the Line tool's chain (sketch.md section 2), sketch patterns
(sketch-patterns.md), drags (drag-constrain.md).

## What the user does

1. Presses `Spline` in the Draw group, after `Arc`.
2. Clicks point after point. The curve runs smoothly through all of them to
   the cursor. The rules are those of the `Line` tool: a click on the last
   point (its check dot), a double click or Enter ends the curve, Esc ends it
   and keeps the tool, and a click on a free end of curves joined to its
   start closes the loop. A click on the spline's own first point closes it
   smoothly, from three points on. Each click is one undo step, and the next
   click goes on from the point before.
3. The area a closed one bounds shades like every region, so `Finish and
   extrude` works right away.

Afterwards, with the Select tool:

- Dragging a point bends the curve through its new place.
- A double click on the curve adds a point there. The curve shifts a little
  beside it, as it now bends evenly across one more point (0.3 to 1.6 mm on a
  test curve 41 mm wide). Next to an arm it stays as it was on the arm's
  other side. Between two arms it doesn't shift at all, unless a dimension
  holds the length of one of them. The `Add point`
  tile of a selected spline adds one where the spline was clicked. After a
  second press, or once the curve moved off that place, it adds one in the
  middle of its longest piece.
- Delete, or the `Remove point` tile, takes a selected point out of the
  curve while two stay. Of a spline with two points the whole curve goes. A
  point another curve ends on takes that curve along, as for lines.
- Dragging the curve moves the whole spline like a line.
- Construction, box select, Mirror, the patterns and Sweep (path, guide and
  centerline) take a spline like a line.

Constraints:

- Its points are points: Coincident, Horizontal, dimensions and the rest take
  them.

What the other tools say, in a notice at the bottom or in the tip of a greyed
button:

| The user tries | They read |
| --- | --- |
| Trim on a spline | "Trim can't cut a spline yet. Its regions still work: finish the sketch and pick only the area you need." |
| Extend on a spline | "Extend can't lengthen a spline yet. Drag its last point instead." |
| Offset on a spline, or on a chain with one | "Offset takes lines, arcs and circles. Spline 1 is left out." |
| sketch Fillet or Chamfer at a spline's end | "A corner with a spline can't be rounded here. Round the edge of the solid with Fillet." |
| a point held on a spline | "A point can't stay on a spline yet. Use one of the spline's own points." |
| Dimension on a spline | "A spline has no single size. Dimension its points." |
| Tangent with a spline | "Tangent can't take a spline yet" |
| Rib along a spline, or along a chain with one | "A rib can't follow a spline yet. Draw its edge with lines and arcs." |
| Parallel or Equal with a spline | what they need, as for every wrong pick |

A spline that crosses itself bounds the areas its loops enclose, and gives
the warning "The profile crosses itself" where a step reads the whole
profile.

## Data model

- `SketchEntity::Spline { through, closed }` with a `SplinePoint { point,
  handle, back }` per point. `handle` is a sketch point the curve heads for as
  it leaves the point, the end of the point's arm. `back` is how long the arm
  is on its other side, in millimeters. That end lies opposite, so the arm
  keeps one direction and the curve stays smooth. No tool sets either yet.
  The app always writes both. Without `back`, or with one that is not finite
  or not above 1e-7, the length follows from the distance to both neighbors
  (below).
- The id of an arm's end stands for the arm in constraints on lines
  (`Sketch::entity` resolves it to a line from its point to its end).
- `AddSplinePoint { entity, between, point }` names the two neighbors instead
  of a place in the list, `RemoveSplinePoint` and `SetSplineHandle` change one
  point. `SetSplineClosed { entity, closed }` closes or opens it, and leaves a
  spline of two points open. `AddSplinePoint` puts its point between the two
  neighbors in the order points lie along the line from one to the other, by
  their ids where they lie alike.
- An arm's end belongs to its spline: it goes with its point, with the spline
  and when the arm is given back, with the constraints on it.
- After a solve the arms of moved points move along with them, and so do the
  copies of their ends (`sketch_spline::carry_arms`). Mirror and the patterns copy `back`, and a
  sketch scaled onto its first dimension scales it.

Two writers at once:

| Both change | Result |
| --- | --- |
| different points of a spline | both stay |
| both add a point in the same gap | both stay, in the order they lie, whichever entry comes later |
| one adds a point beside one the other deletes | it goes next to its other neighbor, with both gone to the end of the curve |
| one closes it, the other adds, deletes or shapes a point or mirrors it | both stay |
| one drags a point, the other pulls its arm | the arm's end stays where it was pulled to, so the arm gets longer or shorter by the drag |
| one takes back an arm the other pulled since | the arm is gone, a new pull starts one |
| one deletes the spline, the other moves its point | the spline is gone |

`SetSplineHandle` and `AddSplinePoint` take an arm's end the sketch doesn't
have as no arm. Undo of the click that stored an arm someone else pulled since
gives the last row but one as well.

A point the spline names that is missing from the sketch is left out of the
curve.

## The curve

`free_curve::Chain::through` works out one cubic piece per gap from the
points and arms, and nothing of it is saved. The formula is a promise:
another one would change every saved spline, so
`crates/replay-check/tests/free_curves.rs` holds sketches of splines bit for
bit, natively and on the web. It uses only `+ - * /` and `sqrt`.

1. A point no more than 1e-7 mm from the last one kept is left out, together
   with its arm. So are points at the end of a closed curve that near its
   first one. A closed curve with fewer than three points left is open, and
   with fewer than two left there is no curve.
2. The parameter `h` from a point to the next is the square root of their
   distance `d`, so close points don't make the curve swing.
3. An arm is used when its end lies more than 1e-7 mm from its point. The
   control point after the point is the arm's end, the one before the point
   lies opposite. It is `back` away, or without a usable `back` as far as the
   arm's end times `h` before the point over `h` after it, and as far as the
   arm's end at a free end of the curve.
4. A used arm splits the curve. What lies on one side knows nothing of the
   other, so with a stored `back` dragging the next point leaves the curve
   before the arm alone.
5. Between used arms and free ends the speeds `v` at the points solve one
   equation per point without an arm, `P` being the points and the smaller
   index the one before:
   `v[i-1] / h[i-1] + 2 (1 / h[i-1] + 1 / h[i]) v[i] + v[i+1] / h[i] =
   3 ((P[i] - P[i-1]) / d[i-1] + (P[i+1] - P[i]) / d[i])`.
   At a free end the terms of the missing side fall away. So the bend runs on
   across a point without an arm and fades out at a free end. An arm gives
   three times its side over `h`. A closed curve without arms has the same
   equation at every point, going round.
6. The control points beside a point without an arm lie `v h / 3` from it.

A point very close to another still matters: two points 0.001 mm apart give a
curve about 1.1 mm away from the one after they are joined, on a test curve
41 mm wide. The curve nearly stops between them, so it stays bounded and is
the same on every machine.

Crossings with lines, arcs, circles and other splines come from
`curve_crossings.rs`. Each piece of a spline between crossings is a fragment of
the profile named like a piece of a line (naming.md, section 7 for closed
splines). The two ends of an open spline on one spot join there and don't
cross. The area between curves is exact, that of a flat face the kernel
measures is about 0.01 % off. Sides
of an Extrude are spline surfaces with one name per fragment, so a Fillet on
one holds while its points move. The volume and center of mass of a body with
such a side are summed piece by piece (`measure_volume` in
`crates/occara/cpp/shape.cpp`), since the kernel's integral over a whole side
is up to 0.2 % off.

## Tests

- `crates/modeling-module/tests/splines.rs`: the curve, areas, crossings,
  bodies with Fillet and Shell, arms, patterns and edits of two writers.
  `spline_names.rs`: the names of the pieces while points come and go.
- `crates/modeling-workspace/tests/spline_tool.rs`: the tool and the
  refusals. `crates/cadara/tests/sketch_splines.rs`: all of it through
  the workspace.
