# 3D path

Scope: the 3D path step of a Part, a line through typed points in space with
a round bend at each, which a Sweep follows. Fusion, Onshape and SolidWorks
draw it in a 3D sketch. Here it is a step of its own, so a pipe, a cable or
a handrail needs no sketch and no helper plane.

Builds on: the step dialogs (`steps.md`), typed numbers with expressions,
the Sweep path (`sweep-path.md`) and round sweep profiles (`sweep-loft.md`).

## What the user does

1. `3D path` sits in the Create group after Coil. The tool search finds it
   by its name and by "3d sketch", "routing curve" and "route". It is never
   greyed and has no key.
2. A new path has two points, the part's origin and one 20 mm above it, and
   a Bend radius of 5 mm. The view frames it beside the dialog, numbers its
   points and draws it through the model.
3. The dialog has a row per point, which says where it lies ("Y 60, Z 10
   mm"), and shows the numbers of one point, the open one, under its row:
   - X, Y and Z, the distances along the part's axes.
   - From, `Previous` (the point before) or `Origin` (the part's origin).
     The first point is always measured from the origin. Switching leaves
     the point where it is and writes the new distances. A distance that
     stays the same keeps its expression.
   - `Own bend radius`, a checkbox that gives this bend a Radius of its own,
     greyed at the ends of an open path, which have no bend.
4. A click on a row, or on a point's number in the view, opens that point
   and types into its X. Tab runs through the numbers of all points. Where
   the numbers in the view lie close together the nearest one opens. A list
   longer than the window scrolls, and scrolls to the point that opens.
5. `+ Add point` puts a point after the open one and opens it: halfway to
   the next point, which after the last one of a closed path is the first,
   or after the last one of an open path 20 mm on in the direction of the
   last leg. Halving a leg halves its expressions too ("rise" becomes
   "rise/2" twice).
6. The cross on a row removes the point, down to two. The points after it
   stay where they are: the next one takes over the distances of the one
   removed, with expressions added up ("rise + 20 mm").
7. Below the points come Bend radius, the radius of every bend without its
   own, and Closed, which runs a leg back to the first point.
8. A sheet on a small screen shows one point at a time with arrows to the
   ones beside it and a cross to remove it. Opened short it ends at
   `+ Add point`, so point after point is typed without opening it.

Every X, Y, Z and radius takes expressions and parameters. The status line
names the point of a number it is about ("Point 3, ...").

## The path

- Each turn is rounded by an arc of its radius that touches both legs. A
  point the path runs straight through (a turn under 0.1 degrees) has no
  bend. Bends may use up a leg between them, which then has no length.
- The step makes no body. A path that fails builds no curves and stops the
  sweeps along it, and still shows as straight legs, so it can be mended:
  - "The bends at points 2 and 3 don't fit between them. Use a radius up to
    14 mm." names the tightest leg.
  - "The path turns back on itself at point 3. Move the point."
  - "Points 2 and 3 lie in the same place. Move one of them." On the last
    point of a closed path: "Points 1 and 5 lie in the same place. Remove
    one."
  - "Two points can't close a path. Add a third point, or turn off Closed."
- A radius of 0 leaves a corner. The path builds, and a sweep along it says
  "The 3D path turns at a corner. Give each of its bends a radius above 0."
- An open path whose last point lies on the first builds, and a sweep along
  it says "The path ends where it starts. Remove the last point and turn on
  Closed."

## Using it

- The path draws in the view like a sketch curve. A click on any part of it
  picks the whole path. Its Design row has an eye, and it hides once a Sweep
  follows it, like a sketch.
- A selected path offers `Pipe or tube` and `Edit path`.
- The Path field of a Sweep takes it, alone or joined with sketch curves and
  edges that meet its ends smoothly, and says "1 path". A guide rail and a
  Loft's Centerline don't take it.
- Without a sketch in the part, Sweep opens on a round profile.
- Deleting the path leaves the sweep with "The 3D path of this sweep was
  deleted. Pick another path."

## What is stored

`ModelingOperation::Path(Path3d)` (`operation/path.rs`): the points with
their ids, what each is measured from, their offset and own radius, the
path's radius and whether it closes. `Path3dChange` sets the points, the
radius or Closed. A sweep names it as `PathCurve::Path`.

The ids of the points name the faces swept along the path: a leg by the
point it starts at, a bend by its own point. Moving a point or adding one
elsewhere keeps the names, so a Fillet on the sweep holds. A new point
renames only the leg it splits.

`BuiltModel::paths` holds the points and curves of every path for the view.

## Left out

- Arrows on the points, to drag them in the view.
- Points on vertices, sketch points and circle centers, which follow them.
- Legs typed as an angle and a length.
- Splines.

## Debug driver

`msg add:path` opens the dialog. `msg pathpoint:<n>` opens the n-th point,
counted from 1, and `msg pathpoint:add` adds one. `msg value:x=<mm>`,
`y`, `z` and `radius` type into the open point, `msg value:bend_radius=<mm>`
into the path's. `docs/debug-driver.md` lists the rest.
