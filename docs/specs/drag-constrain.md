# Drag to constrain: automatic constraints and driven dimensions

Status: accepted, with the open questions decided as recommended.

Scope: constraints a point drag adds when it snaps, automatic constraints
that break when a drag pulls clearly away, how they differ from user
constraints in the saved sketch, the drag solve, and driven dimensions for
dimensions that would over define the sketch.

Builds on: `sketch.md` (constraint state machine, rule 16 and 17, glyphs,
rulers and dimensions), `sketch-patterns.md` (copies are dependent solver
points), the draft checkpoints of `saved-format.md` (one change per drag),
and `refactor/sketch-tools` (phase 4, see section 9).

Input: "dragging into a snap should add the inferred constraint, and
dragging away again should remove it without feeling clunky". Accepted:
automatic constraints that break past about 15 px, user constraints never
break. Decided for the dimension repro (5 x 5 square, two side dimensions,
a 10 mm diagonal): an over defining dimension is stored as a driven
dimension in one change, showing the measured value. Merged conflicts keep
the red marking.

Revised after drags were found that latch and never let go and others that
never latch: a snap catches in the zone drawing uses, holds only a small
margin past it instead of up to 15 px, directions are judged by angle at
every length and zoom and capped at the point zones in a drag, a point snap
wins over the curve or axis snap P rides, and release stores only the snaps
the cursor is in the catch zone of.

Decided later: automatic attachments carry one way (what snapped follows
what it snapped onto, never back), a held key or a dialog switch turns
snapping off, a click on an automatic glyph offers Keep and Remove, and
release stores only snaps held for 120 ms.

## Today

- Drawing tools infer constraints in `sketch_mode.rs`: `draw_snap` snaps a
  click to a stored point, the origin or a line midpoint (10 px), then a
  curve or a sketch axis (6 px), then for a line a direction within 3
  degrees (Horizontal, Vertical, Parallel or Perpendicular to a line it
  starts on). `materialize` turns the snap into `Coincident`,
  `PointOnEntity` or `Midpoint`, `drawn_direction`, `line_tangent` and
  `arc_tangent` add `Inferred` constraints. They are plain `AddConstraint`
  changes in the shape's batch. Nothing marks them as inferred.
- `tool_hover` shows the kinds the next click would add (`ToolState::hints`)
  as glyphs beside the cursor. The hint and the click run the inference
  separately.
- A point drag (Select tool, press on a point, past 4 px) calls
  `drag_solve` every move with the cursor snapped by `snap()`: the target
  lands exactly on a nearby point or curve, but no constraint is added, so
  the point sits on another point without being tied to it.
- `solve_sketch` pulls the dragged point with a soft `Drag` residual (weight
  0.05). Any gap between cursor and point leaves that residual above the
  tolerance, so the solve reports `Inconsistent` and `drag_solve` keeps the
  last converged preview: pulling against a constraint freezes the geometry
  instead of sliding it along its freedom.
- Release commits `drag_release_changes` (one `MovePoint` per moved point,
  copies left out) through `edit_sketch`, one `CheckpointDraft`, so one drag
  is already one undo step inside the draft.
- `add_constraints_placed` refuses an addition that `classify_addition`
  calls `Conflicts`, `Implied` or `Inconsistent`, so the repro's diagonal
  dimension shows "conflict" and is gone.

## 1. What a drag can add

A drag (`viewport/point_drag.rs`) runs the same inference as drawing
(`viewport/inference.rs`), with the dragged point P as the point being
placed. Every snap the drag shows is a constraint it adds.
There is no snap without a constraint any more.

| Snap (in priority order) | Catch zone | Constraint |
|---|---|---|
| A stored point, the origin, a fixed or projected point | 10 px | `Coincident { P, target }` |
| A line midpoint | 10 px | `Midpoint { P, line }` |
| The other end Q of a line ending at P, mirrored in the sketch X or Y axis | 10 px | `Symmetric { P, Q, axis }` |
| A model vertex, projected on commit | 10 px | `Coincident { P, projected point }` |
| A straight model edge's midpoint, projected on commit | 10 px | `Midpoint { P, projected edge }` |
| A curve, a model edge (projected on commit) or a sketch axis | 6 px | `PointOnEntity { P, curve }` |
| Each line L from A to P horizontal or vertical | 3 degrees | `Horizontal { L }` or `Vertical { L }` |
| Each line L from A to P parallel or perpendicular to another line at A (ending at A, or with A on its body or midpoint) | 3 degrees | `Parallel` or `Perpendicular { L, other }` |
| A line L ending at P on a circle or arc, touching it | 8 degrees | `Tangent { circle, L }` |
| An arc with P as start or end, leaving a line at P (ending at P, or with P on its body) | 8 degrees | `Tangent { line, arc }` |

- The zones are drawing's (`inference.rs` keeps them all). Pixel zones
  are measured from the cursor to the target, angle zones at the cursor:
  the angle of the line from A to where P lands for its point snap, else to
  the cursor. So a direction catches the same at every line length and
  zoom. In a drag, directions and tangents also catch only while the
  cursor is at most 10 px off them, so a short line keeps the angle as its
  limit and a long line the 10 px. Drawing keeps the angle only, since its
  click commits what the glyph shows.
- Drawing alone adds two more Tangents, which a drag never infers. The
  Circle rim click, the last click of a 2-point or 3-point circle and a
  3-point arc's third click on a line, circle or arc where the two touch
  (8 degrees at the click, judged at the smaller radius, at most 10 px)
  add `Tangent { curve, round }` (`rim_tangent`), touching from inside
  when both centers lie on the same side. A 3-point arc's start or end
  click or a center arc's start click on another arc's end, leaving along
  that arc, adds `Tangent { other arc, arc }` (`end_tangent`). A circle's
  rim click or an arc's third click on a point passes through it (Point on
  curve of that point, never its own center). A center arc's end click
  within a curve's or an axis's snap zone of where its circle crosses it
  ends there, on it (Point on curve). Sketch axes and projected edges get
  no such Tangent.
- The glyph names what is stored: Point on curve for a curve or axis,
  Coincident only for point on point. Hover computes the click's changes
  (`ToolOutput::inferred` names the inferred ones), its glyphs follow the
  cursor and the click commits exactly those.
- At most one point snap (the first four rows) and one direction or
  tangent constraint per line or arc at P, the same limits drawing has.
  A point snap comes first: held direction and tangent snaps it
  contradicts give way to it, and a point or midpoint snap takes the place
  of a held curve or axis snap, so riding an axis into the origin snaps to
  the origin. A direction the cursor is more than 1 px closer to than the
  curve or axis it is near wins over it, as when drawing.
- A snap is held only when the solve with it puts P no farther from the
  cursor than its own catch zone beyond where the snaps held before put it,
  and no farther than all held zones together. Two snaps never pull P
  sideways past their zones (an axis and a perpendicular at the far end
  meeting off the cursor), and a snap P can't get near because of user
  constraints is not held. In pixels, an angle zone is its width at the
  cursor: the distance from A times the sine of the angle.
- Excluded targets: P itself, entities that use P, P's pattern source
  or copies, and for a center the points on its own circle or arc and
  the geometry its drag carries through turned attachments (section 3). A copy point can be dragged and snapped (its constraints drive
  the source, `sketch-patterns.md`), but never onto its own source.
- Only candidates that `classify_addition` calls `Constrains` against the
  sketch plus the constraints this drag already holds are offered. An
  implied one (Horizontal on a line that already is) or a conflicting one
  (Coincident with a point off the line of a Horizontal user line) shows no
  snap and no glyph, the point just follows the cursor, and a refused
  target gives way to the next one in range. The result is
  cached per candidate, so the trial solves run when the candidate changes,
  not every move.
- Curve drags (`viewport/curve_drag.rs`, Select, a press on a curve away
  from its points, past the click travel) snap nothing, as in Fusion: dragging a whole line onto a
  point would snap two ends at once, and the user meant to move it. A line
  drag pulls both ends by the cursor's travel since the press. A rim drag
  pulls a point on the rim under the press by it, and faint pulls keep the
  center in place and the arc ends at their angles while the constraints
  leave them free, so the radius changes (`solve_curve_drag`). A rectangle
  side drags that side and resizes the rectangle, a dimensioned circle
  or arc moves instead, its center and arc ends led by the cursor's
  travel. Breaking (section 3, judged on each pulled end), carrying,
  Cmd, Esc and the one undo step work as for a point drag, each pulled end
  that can't follow the cursor gets a tether and the holding glyph shows at
  the end farthest back. A shift drag from a curve orbits. Projected edges,
  pattern copies and fixed curves don't drag.

## 2. Automatic and user constraints

Automatic constraints are the ones inference added, while drawing or
dragging: everything `materialize` adds for a snap, every `Inferred`
constraint, and the constraints of section 1. User constraints are
everything else: the Constrain tools, dimensions, and the shape constraints
a tool draws by definition (the four Horizontal and Vertical of a
Rectangle). The rectangle's sides are its shape, not a guess.

Stored in the sketch, next to `construction`:

```rust
pub struct Sketch {
    // ...
    /// Constraints inference added, each with the reference that snapped.
    /// A drag pulling clearly away from one breaks it.
    pub automatic: Vec<(Uuid, Uuid)>,
    /// Dimensions that only show their measured value (section 6).
    pub driven: Vec<Uuid>,
}

pub enum SketchChange {
    // ...
    /// `None` keeps the constraint as a user one.
    SetAutomatic { id: Uuid, snapped: Option<Uuid> },
    SetDriven { id: Uuid, driven: bool },
}
```

- The snapped reference is the one that moved onto the other when the
  constraint was inferred: the dragged or drawn point, or a circle drawn
  with its rim through a point. `SetAutomatic` with a reference the
  constraint doesn't use stores nothing.
- `apply_change` prunes both lists of deleted constraints, as it does for
  `dimension_labels`. The saved format changes without compatibility code
  (before 0.1).
- The flag survives reload and Finish, so editing the sketch next week
  behaves like editing it now. A constraint stays automatic until the user
  keeps it (section 4) or a drag breaks it.
- Glyphs of automatic constraints draw their symbol in `DISABLED_INK`
  instead of `INK`, with the same visibility rules (`sketch.md` section 5).
  The tooltip adds a line: "Automatic: a drag can pull it off. Click to
  keep or remove it." Hovering or selecting a curve also shows the
  automatic glyphs on its end points, so they can be found.
- The DOF line and the curve colors count automatic constraints like any
  other. A sketch held only by automatic constraints is fully defined.

## 3. Breaking

The gap is the screen distance between the cursor and where the solve put
P. It is measured in logical pixels, so it means the same at every zoom.

- Snapping in (tentative): when the cursor enters a candidate's snap zone
  (section 1 radii and angles), the drag holds its constraint tentatively.
  The preview solves with it, P lands on the target, and the inferred glyph
  rides beside the cursor as it does while drawing.
- While a tentative snap holds, every point and radius its constraint
  references other than P is frozen in the drag solve. P stays on a point
  it snapped to instead of pulling that point along, and a line snapped
  Horizontal keeps its other end where it was.
- Letting go: a tentative snap holds while the cursor stays within its
  hold zone, the catch zone plus a margin (`HOLD_MARGIN_PX`): 3 px for pixel zones (13 px for
  points, 9 px for curves and axes), 1 degree for angle zones but never
  less than 3 px past the zone's width at the cursor, and for a dragged
  direction or tangent never past 13 px. 3 px is what a touchpad wiggles
  between two moves, so jitter at the zone's edge can't flicker a snap.
  Past it the snap lets go and P follows the cursor.
- Breaking: when an automatic constraint holds P back from the cursor, the
  drag finds it among the tentative constraints, then the stored automatic
  ones on P or on an entity using P, then those on the other ends of the
  lines through P, at most eight. Each gets a trial
  solve without it, and the one whose removal shrinks the gap most is the
  holder, if its removal at least halves the gap. A stored holder breaks
  once the gap passes its hold zone: the zone of its kind on P or its
  lines (a stored Horizontal past 4 degrees at the cursor or 13 px), and
  for one on a far end the pixel hold of its kind (an end coincident with
  the origin past 13 px). One break per move keeps the motion smooth.
- A Tangent of a line or arc ending at P that touches its curve only
  because P lies on that curve (`PointOnEntity` or `Coincident` on P)
  breaks or lets go together with that constraint, so a release never
  stores the Tangent with P off its curve.
- A Tangent of a line and an arc that both end at P never holds P back,
  since the arc turns along with the line. It breaks once the line from its
  other end to the cursor turns off the arc's stored direction at P past
  the tangent hold zone.
- Hysteresis: a candidate that broke or was left in this drag snaps again
  only after the cursor has been outside its catch zone once. A snap let
  go of while the cursor was already outside its catch zone (a jump of
  one frame) catches again as soon as the cursor is back in it.
- Release stores only the tentative snaps whose catch zone the cursor is
  in and that held for at least 120 ms (`SNAP_SETTLE` in `inference.rs`), so a flick
  through a snap stores nothing. A snap released in its hold margin is
  dropped, and P lands where the solve puts it for the cursor without it.
  That solve only drops snaps: it never adds one no frame showed. While the
  cursor is in a snap's hold margin, and for the first 120 ms a snap holds,
  its glyph beside the cursor and above P draws grey, as automatic glyphs
  do (`PointDrag::dropping`).
- User constraints never break. Pulling against them, P slides along what
  they leave free (section 5) and the gap just grows.
- Snaps and breaks are judged with the far end held still of every line
  through P whose direction an automatic constraint sets (stored or
  tentative), in the trial solves and in the hold and break test. The line or curve an automatic Parallel, Perpendicular or
  Tangent sets such a line against holds still too, unless it snapped onto
  P's geometry by that Tangent, and an arc through P keeps its other end. So an automatic Horizontal on a free line breaks when its
  end is pulled up past its hold zone. Lines held by user constraints are
  judged with their far ends free: a rectangle corner snaps onto a point
  and the rectangle resizes, and a free line with a user Horizontal may
  snap by moving up whole, as in Fusion. User constraints never break.
- The holder search tries each candidate alone, and when no single one
  halves the gap but removing all of them together does, the one whose
  removal shrinks the gap most is the holder. So a corner held by an
  automatic Horizontal and an automatic Vertical breaks them one after
  the other and leaves its far ends where they were.
- Automatic attachments (`Coincident`, `PointOnEntity`, `Midpoint` and
  `Tangent` with a snapped reference) carry one way: what snapped follows
  what it snapped onto, never back. A circle whose center snapped onto a
  free square's edge slides along the edge when dragged and breaks off
  past the hold, the square stays still. Dragging the square carries the
  circle across the edge, along it the circle stays where it was. Chains
  carry downward (a line end on that circle's rim follows the circle), and
  nothing pulls up. One exception, as in Fusion: when the automatic Point
  on curve of points on the rim of a circle or arc alone pin its center,
  and those points' geometry moves freely, a drag of the center turns them
  around and carries that geometry (`sketch_solve::turned`, found once per
  drag). A rim drag does the same when they alone pin the radius and
  their geometry can follow a new radius (`sketch_solve::rim_turned`): the
  circle resizes and the points follow its rim. When the constraints hold
  the radius, the rim drag moves the circle and carries them like a center
  drag, and one through a triangle with dimensioned sides breaks one Point
  on curve past its hold. The carried geometry takes no snaps. A 3-point circle drawn through a free triangle's corners then
  carries the triangle when its center is dragged and deforms it when its
  rim is. Every other automatic attachment still breaks when pulled.
  Direction
  constraints (Horizontal, Vertical, Parallel, Perpendicular) carry
  nothing and break past their hold as above. A
  carried line they direct keeps the ends no attachment moves still, and
  they break at once when the carried end can't stay on what it snapped
  onto with them (a line end on a rim slides along it to stay
  Horizontal until the circle has moved too far). An
  automatic `Symmetric` moves P mirrored when Q is dragged, and a drag of
  P is judged with Q held still, so it breaks past its hold. User
  and shape constraints tie both ways.
- When what is carried can't follow (a user dimension holds it), the
  attachments carrying it break at once and it stays where the drag found
  it. Anything that moved only through a constraint that breaks goes back
  to where the drag found it.
- Holding Cmd (Ctrl off macOS, Cmd in a browser on a Mac too) while
  drawing or dragging turns snapping off: drawing infers nothing and a drag
  holds no snap. A drag with it held also carries nothing: the automatic
  attachments P or a curve through it snapped with, and those snapped onto
  P's geometry, let go, and release deletes those the drag moved more than
  2 px apart. SolidWorks and Fusion use Ctrl for this, Onshape Shift. Shift already orbits and drags value
  handles freely, and Ctrl with a click is a right click on macOS. The
  sketch dialog's "Snap and add constraints" switch does the same for
  touch, until it is checked again.

While near (gap above 2 px): a dashed tether in `DISABLED_INK` from P to
the cursor. When an automatic constraint is the one holding P, its glyph
shows beside P in `ACCENT` with the tether, so the user sees what will let
go. At the break the glyph disappears and P jumps to the cursor. Against
user constraints the tether stays thin and nothing is highlighted.

Esc during a drag cancels it: the preview drops and nothing commits.

## 4. Keeping an automatic constraint

Applying the same constraint with the Constrain tools keeps it: today's
rule 17 path ("Already horizontal") finds the automatic equivalent through
`has_equivalent` and commits `SetAutomatic { automatic: false }` instead,
with the notice "Horizontal kept". So does applying one that automatic
constraints only imply: a Symmetric of the other corner pair keeps the
snapped one (`sketch_solve::implying_automatic`), the notice naming what
it kept. Geometry first and constraint first both work. Clicking an automatic constraint's glyph selects it and shows Keep
and Remove beside it (replacing an earlier keep on click), so coincident points and a point on the origin, which no
second pick can reach, can be kept or removed. An automatic Coincident
shows a glyph for this. Selecting a glyph and pressing Delete removes an
automatic constraint like any other.

Dimensions are never automatic. Editing a geometry's dimension does not
touch the automatic constraints on it.

## 5. The drag solve (`sketch_solve`)

```rust
/// A live drag: the solved preview and how far the cursor is from the dragged point.
pub struct DragSolve {
    pub positions: Vec<(Uuid, Point2D)>,
    pub radii: Vec<(Uuid, f64)>,
    pub gap: f64,
    /// Automatic attachments whose snapped geometry can't follow the drag, and directions on it.
    pub stuck: Vec<Uuid>,
}

pub fn solve_drag(
    sketch: &Sketch,
    point: Uuid,
    target: Point2D,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
) -> Option<DragSolve>;
```

- Two passes. Pass 1 solves with the soft `Drag` pull, as today. Pass 2
  solves again from pass 1's result without the pull, so every constraint
  holds exactly and P sits at the nearest reachable position. The status
  comes from pass 2: `None` only when the constraints contradict each other,
  never because the cursor is out of reach. This replaces the freeze of
  today's `drag_solve`.
- `held` are the tentative constraints, `frozen` the points (and circles,
  for their radius) section 3 freezes. Points outside P's connected
  geometry at press time (shared points, constraints and pattern links) are
  frozen too. They don't move today either, freezing them makes a tentative
  snap onto them hold.
- Each move solves from the stored sketch, not the last preview, as today,
  so nothing drifts over a long drag.
- The geometry P's group follows through automatic attachments is held
  still. What the group carries is left out of the two passes and solved
  after them, level by level down the attachments, with everything above
  held still and circle radii kept, except that a circle whose rim snapped
  through points resizes to keep passing through them (a two point circle
  drawn through two corners of a rectangle grows as a corner is dragged
  away). Each carried point that snapped onto
  a point, a center or a midpoint first moves with it, so a line end on a
  rim rides along with the circle. A level that doesn't converge reports
  its attachments in `stuck`, and the drag breaks them.
- `Drag` and fixed points come from `sketch-solver`, and `analyze` and
  `determined` ignore drags.
- A drag keeps what its moves share (`DragSolver`): the group it solves as
  a solver system, and the structure and factorization order of that
  system (`sketch_solver::Plan`). It prepares them again when anything in
  the sketch it solves differs, an edit by someone else included, or the
  snaps held, the points frozen or the points pulled do, and keeps the four
  it used last, so a snap tried and dropped costs no new preparation. Every
  move still starts from the stored sketch and lands on the same bits as a
  solve of its own, so what is kept never decides where a point goes.
- A point its constraints pin keeps the first solve of a state (the snaps
  held, how many constraints broke and whether the drag is free) for as
  long as the state lasts. The constraints may allow another place for it,
  such as the mirror image of a corner two lengths hold, and a far cursor
  would pull the solve over to it. The second move in a state looks whether
  they pin the point, so a drag starts without that check.

Driven dimensions are left out of `translate` (section 6), so they never
hold a drag.

## 6. Driven dimensions

A driven dimension measures and never constrains (SolidWorks and Fusion
call it driven, Onshape shows it as a reference).

Created:
- When the ruler converts (`sketch.md` section 4) the dimension is tried
  with its measured value. If `classify_addition` calls it `Implied` (it
  takes no freedom, the repro's diagonal), it is added as driven right away:
  `AddConstraint` plus `SetDriven { driven: true }` plus its placement in one
  `edit_sketch` batch, one undo step. No value field opens, the notice says
  "Driven dimension: the sketch already defines this".
- A dimension that takes freedom opens the value field as today. If the
  typed value can't be reached (`Conflicts`), it is refused with today's
  notice, since a driven dimension would not show what the user typed.
- Constraints other than dimensions keep rule 16 and 17: refused with the
  conflict flash, or "Already ...".

Shown: the value in parentheses, "(7.07 mm)", in `DISABLED_INK`, with the
same extension lines and placement as a driving dimension. The tooltip says
"Driven dimension: shows the measured value". It updates whenever the
geometry moves, during drags too, because its value is measured from the
current or previewed positions, never read from the stored `value`.

Stored: the constraint keeps its kind (`Distance`, `PointLineDistance`,
`Radius`, `Angle`) and the id goes into `Sketch::driven`. `translate`,
`classify_addition`, `sketch_definition` and the DOF count skip driven ids.
The stored `value` is written at creation and otherwise ignored. A driven
dimension can't hold an expression.

Making it driving: a press and release on its value (or `msg dim:<n>`)
opens its value field.
Committing a value tries the dimension as driving: if it now takes freedom
(the user deleted what defined it) and the value is reachable, it commits
`SetConstraintValue` plus `SetDriven { driven: false }` in one batch.
Otherwise the field closes with a notice naming the constraints that define
it ("Still defined by Distance 20 mm", "other constraints" when the search
names none), marked like a refused constraint's, and it stays driven. It never turns driving on its own.

Collaboration: the choice is made once, in the user's own edit, and stored
as a change, so replays and merges are deterministic. A merge that over
defines a sketch keeps today's red marking and converts nothing.

## 7. Undo

- One drag is one `edit_sketch` batch, one `CheckpointDraft`, one undo step:
  the `MovePoint`s, `AddConstraint` plus `SetAutomatic` for each snap held at
  release, and `DeleteConstraint` for each stored automatic constraint the
  drag broke. A constraint snapped and broken within the same drag never
  reaches the batch.
- `supersedes` needs no change: sketch changes never supersede each other
  (`ModelingChange::sets_same_field` has no sketch arm), and a drag commits
  once on release, so an edit draft records each drag's batch as it is.
- Undo inside the draft restores positions and broken constraints
  together. Finish keeps the whole draft one undo step, as today.

## 8. Patterns and projected geometry

- Dragging a copy point moves its source through the solver (as today) and
  can snap. The added constraint references the copy, like a constraint the
  user puts on a copy. Snapping onto a copy works like onto drawn geometry.
- Patterns are not constraints and never break. A pattern's copies never
  hold `automatic` constraints they didn't get by a snap.
- Projected points and edges are fixed: they are snap targets
  (`Coincident` with a projected point, `PointOnEntity` on a projected edge)
  and frozen targets by definition. A drag on a projected or fixed point
  moves nothing, as today.
- Model vertices and edges snap with automatic projection, like Fusion's
  "Auto project edges on reference": every named vertex and edge of the
  model shown (`BuiltModel::projectable`, `ModelSnaps`), projected onto
  the sketch plane, the one nearest the plane where projections overlap,
  that lies on the sketch plane or that the view shows at the cursor, not
  hidden behind a face or the slice. They snap in the same zones in
  drawing and point drags. Vertices rank after the sketch's own points,
  midpoints and mirrors, then the midpoints of straight edges, edges after
  its curves and before the axes. Projections meeting at a model vertex
  share one point (`resolve_projected_edges`). A
  release that stores a snap onto one stores just that vertex or edge as a
  projection (`SketchEntity::Projected`) in the same undo step, which then holds still like any
  projected geometry. A snap the drag lets go of stores nothing.

## 9. What this needs from `refactor/sketch-tools`

That branch makes tools return the changes they would commit, makes hover
draw exactly those, and lets drags reuse the inference. Drag-constrain
needs, from it or added here if it lands without them:

1. One inference function for drawing and dragging that returns the snapped
   position and the full `SketchConstraint`s, not only `ConstraintKind`
   hints, against a subject that is either a point the tool will
   materialize or an existing point (P).
2. Excluded geometry as an input (P, its entities, its pattern relatives).
3. The `classify_addition` filter inside the inference, so hover never
   shows a constraint the click or release won't add. Drawing needs it too:
   today a drawn line can pick up an inferred constraint that over defines
   the sketch.
4. Tool output that tells inferred constraints from shape constraints, so
   `SetAutomatic` is added in one place for drawing and dragging.

## 10. Debug driver

Drags already work with `move`/`press`/`move`/`release` in separate command
files (`CLAUDE.md`: batching hides timing bugs). Add:

- `dump` lists each constraint of the active sketch with its kind and
  `auto`, `user` or `driven`, and during a drag the drag state: the dragged
  point, `gap_px`, the tentative constraints and the constraints broken so
  far.
- `key Escape` during a drag cancels it (no new message).
- `hold [cmd|ctrl|shift]...` holds modifiers for the following `move` and
  `press` lines, `hold` alone lets go. `msg snap` and `msg snap:off` set
  the dialog's snapping switch, `msg keepcon` keeps the selected automatic
  glyph.
- Keeping goes through the existing Constrain path (`uipress` on geometry,
  `msg constraint:<name>`), driven dimensions through `msg dim:<n>`,
  `msg dimval:<v>` and `msg dimcommit`. No other new messages.
- `CLAUDE.md` gains the drag semantics under "Drawing tools infer
  constraints", `docs/debug-driver.md` the `dump` fields.

## Acceptance criteria

Each step in its own command file with a short sleep, coordinates from a
`shot` of a fresh XY sketch. "Auto" and "user" are read from `dump`.

1. Draw a free slanted line and a free point Q 100 px away. Drag the line's
   end to 5 px from Q: `dump` shows a tentative `Coincident` and P at Q.
   Release: one new constraint, `auto`. `msg undo` removes the move and the
   constraint in one step.
2. Same setup, drag to Q, then on to 12 px from Q: P stays on Q, gap about
   12. Releasing there adds no constraint and leaves P at the cursor. On to
   18 px instead: the constraint is broken, P is at the cursor. Release:
   no new constraint.
3. After the break in 2, move back to 12 px from Q: no snap. Then to 5 px:
   it snaps again.
4. Drag the end of a slanted line to within 2 degrees of horizontal: a
   tentative `Horizontal`, the line exactly horizontal, its other end
   unmoved. Release, then drag the same end up past 4 degrees: the
   `Horizontal` breaks, `dump` shows it gone after release. A 40 mm line
   at 10 px per mm catches `Horizontal` once the cursor passes within
   10 px of horizontal and lets go past 13 px.
5. A `Coincident` made with the Coincident tool: drag one of its points
   60 px away. It never breaks, the constraint count is unchanged after
   release.
6. A line with a user `Horizontal` whose other end is held, for example on
   a fixed point or with a dimensioned length from a fixed point: drag its
   end to 5 px from a point 40 px above. No tentative constraint, no glyph,
   release adds nothing.
7. A line drawn from the origin (auto `Coincident` with the origin): drag
   its origin end 20 px away. The constraint breaks, the end follows.
8. A line end on a circle (user `PointOnEntity`) whose center sits on the
   origin and whose radius is dimensioned: drag the end outward and around.
   The end keeps sliding along the circle toward the cursor's angle instead
   of freezing.
9. Select a line with an automatic `Horizontal`, press Horizontal: notice
   "Horizontal kept", `dump` shows it `user`, the constraint count is
   unchanged.
10. Rectangle from two clicks: its four `Horizontal` and `Vertical` are
    `user`.
11. The repro: 5 x 5 rectangle, two side dimensions, then the
    diagonal between two opposite corners: `dump` shows a `driven`
    `Distance`, the DOF count is unchanged, `shot` shows "(7.07 mm)". Change
    a side dimension to 6: it shows "(7.81 mm)".
12. Delete one side dimension, `msg dim:<n>` on the driven diagonal, type 8,
    commit: it is driving, the sketch solves to an 8 mm diagonal.
13. A mirror pattern of a line: drag a copy endpoint onto a free point. The
    constraint references the copy, the source moved.
14. `msg save`, quit, reopen: the automatic and driven flags are unchanged.
15. Press on a point, drag 50 px onto another point, `key Escape`: nothing
    committed, the draft's undo depth is unchanged.

## Scenario tests

`crates/cadara/tests/drag_scenarios/` runs the 28 drag scenarios (`s01` to
`s25`, `x01` to `x03`) through the Part workspace without a window: each
draws its sketch with the tools and drags with the Select tool like a hand on
a touchpad, on a clock the test steps, and checks what is stored, what moved,
Undo and Esc. `crates/modeling-workspace/tests/point_drag.rs` checks the drag
rules on `PointDrag` alone. The scenarios need the debug driver, so a
`--release` run without the `debug-driver` feature builds them empty and
reports 0 tests.

## Branch cut

- `feat/driven-dimensions` (S, `modeling-module`, `cadara`), needs nothing
  new and can start right away: `Sketch::driven` and `SetDriven`, `translate`
  and the classifiers skipping driven ids, creation on ruler conversion,
  the parenthesized display, making one driving again, `dump`, tests in
  `modeling-module/tests/` (a driven dimension takes no freedom, follows the
  geometry, never conflicts).
- `refactor/sketch-tools` (built, `ToolOutput::inferred`) with section 9.
- `feat/drag-constrain` (M, after both), commits in order:
  1. `feat(modeling-module)`: `Sketch::automatic` and `SetAutomatic`, pruned
     on delete.
  2. `feat(modeling-module)`: `solve_drag`, two passes with held and frozen
     geometry, with tests (out of reach slides, a held snap stays on a
     frozen target, contradictions still fail).
  3. `feat(modeling-workspace)`: inferred constraints marked automatic
     when drawing.
  4. `feat(modeling-workspace,cadara)`: drag inference, tentative snaps,
     breaking and hysteresis, the tether, Esc cancel.
  5. `feat(cadara)`: keeping an automatic constraint, automatic glyphs.
  6. `docs`: `CLAUDE.md`, `debug-driver.md`, `dump` fields.

## Decided questions

Decided as recommended below.


1. Should automatic constraints stay breakable after reload and Finish, or
   become user constraints when the draft is accepted? Recommendation:
   stay breakable (section 2), so a sketch reopened later reacts to drags
   the same way. Fusion and Onshape have no such class, so either is new to
   users, and keeping it is the one that matches the rule "automatic
   constraints break, user constraints never do".
2. Should the Rectangle's sides be automatic, so a corner can be pulled into
   a trapezoid? Recommendation: no, they are the tool's shape (section 2).
   A user who wants a free quadrilateral draws lines.
3. Keeping an automatic constraint only by applying it again, or also a
   `Keep` action on its glyph? Recommendation: only applying it again in
   0.1. Glyphs have no menu yet, and the tooltip names the way. Changed
   later: a click on the glyph keeps it too, since coincident
   points can't be picked twice.
4. A dimension whose typed value can't be reached: refuse (as specified) or
   store it as driven? Recommendation: refuse. The repro's case (a dimension
   the sketch already defines) becomes driven before any value is typed,
   and storing a value the geometry can't show would be confusing.
