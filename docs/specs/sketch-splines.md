# Sketch splines: smooth curves through points

Scope: the Spline drawing tool, shaping a spline by its points and arms,
Tangent at its ends, the regions it bounds, and what the other sketch tools
say about it.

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

- A click on the spline, on one of its points or on an arm end shows the
  arms: a thin line through each point with a dot at both ends. On a phone
  (where the view cube is small) only the selected point shows its arms, so
  a click on the curve alone shows none there.
- Dragging a point moves it and its arm with it. Dragging either end of an arm
  turns the curve at its point, and a longer arm holds that direction longer.
  The other end turns along and keeps its length, so a pull along the arm
  bends one side of the curve only. At a free end of the curve the arm has one
  length for both sides, so a pull on either end bends the curve and a
  dimension on the arm does too. While a constraint holds the arm's direction,
  a pull changes the length alone. While a dimension holds the length of the
  pulled side, a pull only turns the arm, and one along the arm does nothing.
  A dashed line then runs from the held end to the cursor, with a lock beside
  the end, clear of the values and points. The point never moves with its
  arm's end. An arm end snaps to nothing. The arms start where the curve has
  them, so the first pull bends from there. With an arm in place, dragging the
  points on one side of it leaves the curve on the other alone.
- A double click on the curve adds a point there. The curve shifts a little
  beside it, as it now bends evenly across one more point (0.3 to 1.6 mm on a
  test curve 41 mm wide). Next to an arm it stays as it was on the arm's
  other side. Between two arms it doesn't shift at all, unless a dimension
  holds the length of one of them. The `Add point`
  tile of a selected spline adds one where the spline was clicked. After a
  second press, or once the curve moved off that place, it adds one in the
  middle of its longest piece.
- Delete, or the `Remove point` tile, takes a selected point out of the curve
  while two stay. Of a spline with two points the whole curve goes. A point
  another curve ends on takes that curve along, as for lines. Delete on an arm
  end gives the arm back to the curve. Where a point becomes the last one and
  its arm has to change its length, the dimensions that held it go, and a
  notice names them: "Deleting Point 4 removed Distance 12 mm".
- Dragging the curve moves the whole spline like a line.
- Construction, box select, Mirror, the patterns and Sweep (path, guide and
  centerline) take a spline like a line. A copy shows no arms, since it
  follows its source.

Constraints:

- Its points are points: Coincident, Horizontal, dimensions and the rest take
  them.
- An arm end takes Coincident and dimensions as the point it is. Horizontal,
  Vertical, Parallel, Perpendicular and Tangent take it as its arm, also
  with the arm's own point picked beside it. An arm end, its point and a line
  take an Angle. A click on an arm end nobody used yet stores the arm first.
- A dimension holds the length of each side of an arm. A click with
  `Dimension` on the arm end toward the next point and on the arm's point
  gives the length there, a click on the other end alone the length on that
  side. It is a dimension like every other one: a value with a unit, an
  expression, parentheses when something else sets it, and a value of 0 or
  less is refused. At a free end of the curve both sides are one and take one
  dimension. When points go and a middle point becomes the last, a dimension
  on the side toward the point before stays as that one. The other end takes
  nothing but its own length and that angle: "Only its own length can be set
  on this side of an arm. Pick the arm's other end instead."
- Both sides of a used arm (one at a free end) count as free until something
  holds them, also at splines saved before that dimension existed. Such a
  sketch may have read `Fully defined, nothing can move` and now says what is still free, though
  nothing in it moved. An arm nobody used follows the points and counts for
  nothing. `Show what is still free` shows every used arm, with its free ends
  marked.
- `Tangent` on a spline and a line, arc or other spline that share an end
  turns the spline's arm there into the direction of the other curve and
  holds it. A fixed spline stays and the other curve turns to it. Two curves that share both ends take one Tangent per corner, the
  second press holds the other. The glyph and the notices name it as Tangent
  with both curves.
- `Tangent` with any curve that shares no end holds the two where they come
  nearest to touching, and the place slides along while either moves. At the
  end of an open curve it stops, and so it does where a curve bends back, as
  in a dent. The direction there is held as well, so what shows as Tangent
  touches and runs along. Where that can't be, as with a line held steeper
  than the dent ever gets, the sketch can't be solved, like with any other
  contradiction, and nothing moves. Two curves that cross at exactly a right
  angle can't be solved either, until one is turned a little.
- `Coincident` holds a point anywhere on the curve, also on a projected one. A
  point drawn or dragged near it snaps onto it, and a line that ends there
  along the curve takes Tangent, as on an arc. Past the end of an open curve
  it slides straight on, as past the end of a line.

## Trim and Extend

- Trim cuts a spline where other curves cross it, and what is left runs where
  it ran to within 1e-9 mm. A closed one opens, one cut in its middle becomes
  two. The new end is held on the curve that cut it.
- A cut gives its new end and the nearest point that stays an arm, which hold
  the curve there. A point that had one keeps its direction, and the side
  toward the cut gets shorter. An open end without an arm needs none. The
  points further away stay as they were.
- A dimension or constraint that held the length or the end of an arm the cut
  or Extend makes shorter, on either of its sides, goes, as Equal and Midpoint
  of a trimmed line do, and the notice names it. What holds the arm's direction
  stays.
- Extend runs the curve straight on from its end to the first curve it meets.
  The old end stays a point of it and gets an arm, so the part before does not
  move.
- Such an arm is like one the user pulled. It keeps its direction when the
  points beside it are dragged, until Delete on its end gives it back and the
  curve bends evenly there again.
- `Add point` is exact between two arms, as after two cuts in one gap. Elsewhere
  it moves the curve a little, by 0.3 to 1.6 mm on a test curve 41 mm wide.

What the other tools say, in a notice at the bottom or in the tip of a greyed
button:

| The user tries | They read |
| --- | --- |
| sketch Fillet or Chamfer at a spline's end | "This doesn't work with a spline. Extrude it, then use Fillet or Chamfer on the edge of the solid." |
| one of its own points held on it | "This point already shapes the spline" |
| Dimension on a spline | "A spline has no single size. Dimension its points." |
| Rib along a spline, or along a chain with one | "A rib can't follow a spline or an ellipse yet. Draw its edge with lines and arcs." |
| Parallel or Equal with a spline | what they need, as for every wrong pick |

A spline that crosses itself bounds the areas its loops enclose, and gives
the warning "The profile crosses itself" where a step reads the whole
profile.

## Data model

- `SketchEntity::Spline { through, closed }` with a `SplinePoint { point,
  handle, back }` per point. `handle` is the sketch point at the arm's end
  toward the next point, left out while nobody used the arm. `back` is how
  long the arm is on its other side, in millimeters. That end lies opposite,
  so the arm keeps one direction and the curve stays smooth. The app writes
  both between two pieces of the curve. Without `back`, or with one that is
  not finite or not above 1e-7, the length follows from the distance to both
  neighbors (below). At a free end the arm has one length, that of its end:
  `back` is never written there and one sent all the same is ignored.
- When a point becomes a free end or stops being one (points added or
  removed, the curve closed or opened), the curve beside it stays as it was
  (`Sketch::settle_arm_sides`). An arm that leaves a free end gets the length
  it had as `back`. One whose point becomes the last takes the length of the
  side before the point, as that side shapes the curve now. Its end moves
  there, and a dimension that held the end elsewhere goes.
- The id of an arm's end stands for the arm in constraints on lines
  (`Sketch::entity` resolves it to a line from its point to its end). A
  Tangent at a spline's end is stored as a Parallel of the arm and the line or
  other arm, or a Tangent of the arm and the arc
  (`sketch_spline::tangent_changes`), and shown as the Tangent of the two
  curves (`named_by_curves`).
- `AddSplinePoint { entity, between, point }` names the two neighbors instead
  of a place in the list, `RemoveSplinePoint` and `SetSplineHandle` change one
  point. `SetSplineClosed { entity, closed }` closes or opens it, and leaves a
  spline of two points open. `AddSplinePoint` puts its point between the two
  neighbors in the order points lie along the line from one to the other, by
  their ids where they lie alike.
- `SketchConstraint::ArmLength { arm, value }` holds `back` of the arm whose
  stored end is `arm`. While it drives, the arm's `back` is that value after
  every change of the sketch. It goes with the arm, and when the arm's point
  becomes the first of an open curve. When the point becomes the last, it
  turns into the `Distance` from the point to the arm's end with the same id
  and value, as the side it held shapes the curve there. Other dimensions that
  held the arm's end go, also where both sides were as long.
- An arm's end belongs to its spline: it goes with its point, with the spline
  and when the arm is given back, with the constraints on it.
- After a solve the arms of moved points move along with them, unless the
  drag pulls the arm itself, and so do the copies of their ends
  (`sketch_spline::carry_arms`). Mirror and the patterns copy `back`, and a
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
   arm's end times `h` before the point over `h` after it. At a free end of
   the curve it is as far as the arm's end, whatever `back` says.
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

## Points and Tangents along it

The solver knows a spline, a projected curve and an ellipse as a `Curve`
(`crates/sketch-solver/src/curve.rs`) and computes the place a constraint is
about as a point of its own: the one nearest to a held point, or the one where
the curve runs along the other. A held point then lies on the line along the
curve there, a constraint the solver has. Two curves are found where they touch
when the solve starts, and followed from there, so a Tangent never jumps to
another bend. The place followed is the one where their gap and angle are least
together. A Tangent along such a curve is one constraint of the solver that
holds the touch and the direction (`Constraint::Touch`). Where the two run
along each other the place is chosen by the direction, so it takes one freedom
there and two at an end. A straight open spline runs along a line at every
place, so a line Tangent to it takes two freedoms where one is counted, and
such a sketch never shows as fully defined. After arms moved along with their
points, what is held on the curve is solved once more with the arms where they
are.

## Tests

- `crates/modeling-module/tests/splines.rs`: the curve, areas, crossings,
  bodies with Fillet and Shell, arms, arms at a free end, patterns, edits of
  two writers and Tangent. `arm_length.rs`: the dimension on an arm's other
  side, what it holds, when it goes and what is free without it.
  `spline_names.rs`: the names of the pieces while points come and go.
- `crates/modeling-module/tests/held_on_curves.rs`: points and Tangents along
  every curve, drags and what a cut does to them.
  `crates/sketch-solver/tests/curves.rs`: the same in the solver alone.
- `crates/replay-check/tests/spline_cuts.rs`: Trim and Extend leave the curve
  where it was, natively and on
  the web.
- `crates/modeling-workspace/tests/spline_tool.rs`: the tool, the arms and the
  constraint picks. `crates/cadara/tests/sketch_splines.rs`: all of it through
  the workspace.
