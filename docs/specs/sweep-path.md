# Sweep path: chain selection

Scope: how the Sweep dialog's Path field picks sketch curves, Fusion's
`Chain selection` checkbox, what the step stores and how a path that does
not join is reported.

Builds on: selection fields and `PickMode::Curves` (sketch.md), tangent
chains (`Sketch::tangent_chain`), the dialog status block with Pick again
(design-panel.md).

## What the user does

1. The Sweep dialog shows `Chain selection` as a checkbox right under the
   Path field, checked for a new sweep.
2. Checked (today's behavior): a click on a sketch curve picks its whole
   tangent chain, the drawn lines and arcs joined end to end without a
   corner, up to a corner, a branch or where the chain closes. A click on a
   curve of the picked path drops the path, a click on another curve picks
   that curve's chain instead.
3. Unchecked: a click on a curve adds just that curve to the path, a click
   on a picked curve drops just that curve. Curves can be picked in any
   order. A click on a curve of another sketch starts the path over in
   that sketch, since a path lies in one sketch.
4. Toggling the checkbox keeps the curves already picked. Only the next
   click follows the new setting. Toggling is one undo step of the draft.
5. The step stores the setting, so editing the sweep opens with the
   checkbox as it was saved.

## When the picked curves do not form a path

The walk orders the stored curves end to end (`Sketch::joined_path`) before
it builds the spine, so pick order never matters. Projected edges join like
drawn curves, since the walk resolves them to lines and arcs first. A curve
whose end only rides on another curve's body (Point on curve) leaves a gap.
It refuses:

- a gap, a branch (an end shared by three picked curves) or a circle beside
  other curves: "The path curves don't join end to end into one path. Pick
  curves that form one chain without branches."
- a corner between two picked curves, or where a closed path closes: "The
  path turns at a corner. Round the corner with an arc, or pick curves that
  join without one."

Both show in the dialog's status block and offer Pick again, which
activates the Path field. While the path is refused the sweep builds
nothing, like any failing step.

A sweep that intersects itself or has no volume fails too, naming the
cause ("The sweep intersects itself. Bend the path less tightly than the
profile's size, or keep its turns apart.", "The sweep has no volume. ...").

Corners are refused because the kernel sweep (`BRepOffsetAPI_MakePipe`)
keeps the profile in its plane past a corner: the part after it comes out
flat (an L-shaped path gives half the expected volume, and the
self-intersection check rejects it with a misleading message). A corner
check names the real cause instead. With chain selection on, a chain only
turns at a corner where its two ends meet (a rectangle with three corners
rounded), which the walk refuses like any corner.

So unchecking the box helps for a sweep along one curve of a tangent chain,
along part of a chain, and along a chosen branch where a chain splits.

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

## What is stored

`Sweep::chain: bool` beside `Sweep::path`, changed by
`SweepChange::SetChain` (undo name "Set chain selection"). A sweep saved
without the field reads it as `true`, so it opens with the box checked, and
its path, stored in chain order, joins in that order and builds as before.
`path` keeps the curves in pick order when chain selection is off, and in
chain order when on. No other saved format changes.

## Fusion choices

- The checkbox's name, place and default follow Fusion's Sweep dialog.
- Toggling it keeps the current pick, like Fusion.
- A disconnected path is an error of the step, not a refused click, so the
  user can pick two separated curves and then the one between them.

## Left out

- Corners. Mitered corners would need `BRepOffsetAPI_MakePipeShell` with a
  corner transition and new face naming for the sweep sides.
- Paths across several sketches or along model edges.
- Adding a second chain to the path while chain selection is on (Fusion
  adds connected chains). A click on another curve still replaces the path.
- Chain selection anywhere else: the Sweep path and guide rail and the Loft
  centerline (sweep-loft.md) are the only fields that pick tangent chains.
  Loft sections pick one region per sketch, and the sketch Offset tool
  picks joined chains of its own (sketch-offset.md).

## Debug driver

`msg chain` toggles the checkbox of the open Sweep dialog.
