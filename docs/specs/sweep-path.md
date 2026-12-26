# Sweep path

Scope: how the Sweep dialog's Path field picks sketch curves and edges of
the body, Fusion's `Chain selection` checkbox, what the step stores and how
a path that does not join is reported.

Builds on: selection fields and `PickMode::CurvesAndEdges` (picking.md),
tangent chains (`Sketch::tangent_chain`, `BuiltModel::edge_chain`), picking
on the body before the step (edge-pick-preview.md), the dialog status block
with Pick again (design-panel.md).

## What the user does

1. The Sweep dialog shows `Chain selection` as a checkbox right under the
   Path field, checked for a new sweep.
2. The field picks curves of shown sketches and edges of the body. Under
   the cursor the nearer of the two on screen wins, and a curve drawn over
   an edge wins over it. A long press lists both. A box takes both.
3. Checked: a click on a sketch curve picks its whole tangent chain, the
   drawn lines and arcs joined end to end without a corner, up to a corner,
   a branch or where the chain closes. A click on an edge picks the edges
   carrying on from it smoothly the same way, so one click takes the whole
   rim of a box with rounded corners. On a box with sharp corners the chain
   is one edge. A click on a curve or edge of the picked path drops the
   path, a click on another one picks its chain instead.
4. Unchecked: a click on a curve or edge adds just that one to the path, a
   click on a picked one drops just that one. They can be picked in any
   order, in several sketches and on the body, which is how a path runs
   from one sketch into another or along an edge between them.
5. Toggling the checkbox keeps the curves already picked. Only the next
   click follows the new setting. Toggling is one undo step of the draft.
6. The step stores the setting, so editing the sweep opens with the
   checkbox as it was saved.
7. Edges pick on the body before the sweep while its preview shows, so the
   rim a groove cuts away still hovers and picks (edge-pick-preview.md). The
   path stays drawn in blue as long as the dialog is open, and the profile
   in orange beside it while a field picks (`picking.md`, "How picks look").
8. A sketch curve or an edge selected before pressing Sweep becomes the
   path, with its chain.

The field says what it holds: "8 edges", "2 curves" or "2 curves and 1
edge".

A profile can sit anywhere along a closed rim, on the wall or across the
edge: a circle on the rim cuts a groove or adds a bead all around.

## When the picked curves do not form a path

The walk orders the stored curves end to end (`walk/sweep_path.rs`) before
it builds the spine, so pick order never matters. Projected edges join like
drawn curves, since the walk resolves them to lines and arcs first. A curve
whose end only rides on another curve's body (Point on curve) leaves a gap.
Curves of one sketch join in the sketch. Curves of several sketches and
edges join in space, where two ends meet when they lie within 0.01 mm and
within the tolerances of their corners, and carry on smoothly within 0.1
degrees. Edges made here and in STEP files of full precision meet exactly.
It refuses:

- a gap, a branch (an end shared by three picked curves) or a circle beside
  other curves: "The path curves don't join end to end into one path. Pick
  curves that form one chain without branches."
- edges that meet more loosely than the kernel sweeps across, as in a STEP
  file with coordinates rounded to 0.001 mm: "The path edges meet too
  loosely to sweep along, as in some imported files. Pick a single edge, or
  draw the path in a sketch."
- a closed path that lies in no plane, since the profile comes back turned
  and its ends don't meet, except for a round profile (sweep-loft.md), which
  builds there: "The path closes without lying in one plane, so
  the profile comes back turned and its ends don't meet. Leave out a curve
  so the path has two ends." A rim whose halves mirror each other, like the
  edge where a cylinder meets another, comes back unturned and builds.

They show in the dialog's status block and offer Pick again, which
activates the Path field. While the path is refused the sweep builds
nothing, like any failing step.

A sweep that intersects itself or has no volume fails too, naming the
cause ("The sweep intersects itself. Bend the path less tightly than the
profile's size, or keep its turns apart.", "The sweep has no volume. ...").

Unchecking the box helps for a sweep along one curve of a tangent chain,
along part of a chain, along a chosen branch where a chain splits, and
along a path with corners.

## Corners

A path may turn at corners, also where it closes, like the sharp rim of a
box or a picture frame. A path in one sketch closes only where its ends lie
on each other, one along edges also across the gap its edges may join over.
The profile meets itself there in a mitre, the
plane that halves the angle, with both sides carried on straight up to it.
With chain selection on a click stops at a corner, so a path past one is
picked curve by curve with the box unchecked.

- A profile whose middle lies on the path sweeps its area times the length
  of the path. Each curve of the path keeps its own side faces.
- Past the corner the profile sits as if turned with the path, about the
  line across both directions. A profile drawn at a corner of a closed path
  sits across the side it is square to.
- Next to an arc the two sides differ a little inside the turn, since one
  bends and the other doesn't, so a narrow ledge stays on the mitre plane,
  as on two sawn pipes.
- The mitres need room: "The path turns too tightly at a corner for the
  profile. Make the profile smaller or the curves beside the corner longer,
  or round the corner with an arc." It shows when a mitre reaches the next
  one or an end of the path, and for a turn of more than 170 degrees, which
  nearly runs back on itself. Two turns to the same side need the more room,
  while a jog to one side and back fits however short it is.
- Only the profile's size in the plane of the turn counts, and a mitre cuts
  only the curves it reaches into. So a run of the path that passes beside a
  corner is left alone, however tall the profile is. Where a curve comes back
  into the reach of its own mitre: "Another part of the path runs too close
  to a corner for the mitre there. Make the profile smaller, or keep the path
  away from its corners." Runs that touch say "The sweep intersects itself.
  ..." as without corners.
- With a corner, the end at the profile is the one named the start, also
  where both ends lie in the profile's plane, as on a U, whatever order the
  curves were picked in. A whole sweep without corners keeps the names it was
  saved with.
- With Orientation `Parallel` nothing turns, so the profile passes a corner
  without a mitre. A curve that runs in the profile's plane, as past a square
  corner, sweeps nothing then and is refused: "With Orientation Parallel a
  curve that runs in the profile's plane sweeps nothing. Choose
  Perpendicular, or leave that curve out of the path."
- Twist, Taper and a guide rail refuse a corner: "Twist, taper and a guide
  rail need a path without corners. Round its corners, or sweep without
  them."

The kernel's own sweep (`BRepOffsetAPI_MakePipe`) keeps the profile in its
plane past a corner, which gives an L-shaped path half its volume. So the
walk (`walk/corners.rs`) sweeps the curves between two corners on their
own, longer than they are, cuts each at its mitres and joins them. Where a
cut would reach another curve of the same stretch, the curves beside the
corners are swept and cut apart from the rest.

## When an edge of the path is gone

The step keeps every edge it was picked with. When a change to an earlier
step removes some of them, the sweep builds nothing and says "4 of the 8
path curves are edges no longer in the model. Pick the path again." Edges a
change adds to the rim, like the rounding of a new Fillet, are not taken in
on their own. The path has a gap there until it is picked again.

When an earlier step splits an edge of the path, like a notch cut across
the rim, the sweep takes all its pieces while they still touch, so a post
set on the rim leaves the groove whole. Pieces with a gap between them build
nothing and say "An edge of the path was split by an earlier step. Pick the
path again.", never a groove along one piece only. A piece picked after the
split is an edge like any other.

Editing the sweep then shows the edges that are left, and opening it drops
nothing. With chain selection on, a click on one of them picks its chain as
it is now. The edges that were in the path before keep the names of the
faces swept along them, so a Fillet on the groove's edge holds.

## When the path misses the profile's plane

The kernel sweep places the profile where the path crosses or touches the
profile's plane, and sweeps it along the whole path from there, so a path
starting anywhere in that plane (at the profile's center, a corner, or
beside it) sweeps through the profile. A path that stays off the plane makes
the kernel keep the profile where it sits and sweep it along a moved copy
of the path, beside the picked curves, like Fusion. The sweep still builds
that shape, so sweeps saved before keep building as before, and warns on
the step, in the dialog's status block and on its Design row: "The path
doesn't reach the profile's plane, so the sweep runs along a moved copy of
it. Pick a path that starts at the profile." Pick again activates the Path
field.

The walk warns (`misses_plane` in `walk/sweep.rs`) when every point of the spine lies on one side of the plane
and farther off it than a tenth of the profile region's size (at least
0.01 mm), so path ends a click left a few tenths off the plane of a large
profile don't warn. Unchecking chain selection makes this common, since
most parts of a chain don't reach the profile.

An arc edge of the body whose circle crosses the plane is turned to start
there, as a drawn arc is.

## What is stored

`Sweep::chain: bool` beside `Sweep::path`, changed by
`SweepChange::SetChain` (undo name "Set chain selection"). A sweep saved
without the field reads it as `true`, so it opens with the box checked, and
its path, stored in chain order, joins in that order and builds as before.
`path` keeps the curves in pick order when chain selection is off, and in
chain order when on.

A path in one sketch is stored in `Sweep::path_sketch` and `Sweep::path`. Any
other path is stored in `Sweep::along`, a list of `PathCurve`, changed by
`SweepChange::SetAlong`, and read instead of the two while it holds
anything. Edges keep a reference to the body before the sweep and an id,
which names the faces swept along them like the id of a sketch curve does.
A sweep saved without `along` builds as before.

## Fusion choices

- The checkbox's name, place and default follow Fusion's Sweep dialog.
- Toggling it keeps the current pick, like Fusion.
- A disconnected path is an error of the step, not a refused click, so the
  user can pick two separated curves and then the one between them.

## Left out

- Round corners in place of mitres, and picking past a corner with one click.
- Edges in the Guide rail field and in the Loft's Centerline, which still
  take curves of one sketch.
- A closed path in no plane for a drawn profile, which would need the
  profile turned back along the way.
- Adding a second chain to the path while chain selection is on (Fusion
  adds connected chains). A click on another curve still replaces the path.
- Chain selection anywhere else: the Sweep path and guide rail and the Loft
  centerline (sweep-loft.md) are the only fields that pick tangent chains.
  Loft sections pick one region per sketch. The Curve of a Rib or a Contour
  flange and the sketch Offset tool pick joined chains of their own, corners
  included (rib.md, contour-flange.md, sketch-offset.md).

## Debug driver

`msg chain` toggles the checkbox of the open Sweep dialog.
