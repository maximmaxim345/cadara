# Moving, turning, scaling and copying sketch geometry

Scope: the Move tool of the sketch's Modify group: what it moves, its dialog
and handles, what happens to constraints and dimensions, and its copies.

Builds on: the selection rules and the constraint names of a sketch
(sketch.md), polygons (sketch-polygons.md), fillets (sketch-fillets.md),
patterns (sketch-patterns.md) and the handles of a placement (ux-core.md).

## What the user does

1. In sketch mode, `Move` at the end of the Modify group opens its dialog in
   place of the Sketch dialog and ends the active drawing tool. The gallery
   also finds it as transform, translate, rotate, scale, resize, copy and
   duplicate. While a pattern, offset, polygon or fillet dialog is open it is
   greyed with "Press Accept or Cancel in the open dialog first", and while the move dialog is
   open so are Mirror, Linear, Circular, Offset, Fillet and Chamfer.
2. What was selected fills `Curves and points`. The field picks: a click
   adds a curve or point, a second click takes it out, a box only adds.
3. `X distance` and `Y distance` shift along the sketch's axes, `Angle`
   turns counterclockwise about the center, which the shift then takes
   along. `Scale` makes the selection that many times as large about the
   center, before the turn. It stays above 0, the others take negative
   values. Each takes expressions and typing like the fillet
   dialog's numbers: the first digit goes to `X distance`, Tab goes on.
4. Handles sit on the center: an arrow along each axis, a square for both
   and an arc that turns. They are the handles of a reference image and snap
   to 1 mm and 15 degrees, with Shift held to nothing. Under a finger they
   are larger. Nothing else in the sketch drags while the dialog is open.
5. `Center` starts at the middle of the box around the selection. While it
   picks, a click on a point puts it there, on a circle or arc on the center
   of that, elsewhere on the place clicked. Its cross goes back to the
   middle.
6. `Copy` leaves the original where it is and adds a copy at the new place.
7. The sketch shows the result at once, also after a parameter changed in
   the Parameters panel, which the sketch and the typed numbers follow.
   Accept leaves one undo step, Cancel and Undo leave none. Esc puts a
   dragged handle back, then a typed number, then ends picking the center,
   and closes the dialog only while it is unchanged.

```
┌ Move ─────────────────────────────┐
│ Set the place, then Accept.       │
│ ! Accept removes Horizontal.      │
│ Curves and points [ 4 curves   ✕ ]│
│ X distance        [ 25 mm       ] │
│ Y distance        [ 0 mm        ] │
│ Angle             [ 30 °        ] │
│ Scale             [ 1 x         ] │
│ Center  [ Middle of the selection]│
│ ☐ Copy                            │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

Accept is greyed while nothing is picked, a number is invalid, the numbers
leave every picked point and radius where it is (also for a copy, which would
lie on its original, and for a circle turned about its own middle) or the
move or copy is refused, and the prompt says why. Tools, constraints, Delete
and Construction answer "Finish the move first." while the dialog is open. A
letter goes into the outlined number, like in every dialog (`ux-core.md` 2.4.1).

## What moves

- The picked points and curves, a curve with all its points.
- A polygon moves as a whole when any part of it is picked, or its center.
- A picked text takes the line it stands on along (`sketch-text.md`). A scale
  scales its height too, and is refused while that follows an expression.
- Curves that share a point with the selection stretch, as when the point is
  dragged. An arc between two moved curves goes along. An arc with one moved
  end keeps its shape round and as many of its constraints as it can, which
  is how a side of a slot moves. When it cannot, the move is refused ("Arc 1
  cannot follow this move. Select it too, or move less.").
- A point held at the middle of a moved line or of two moved points goes
  along, and so does the virtual corner of a fillet whose curves all move. A
  point a curve that is not picked uses stays, like the center of a hole held
  in the middle of a moved rectangle, and what held it there goes.
- Mirror, pattern and offset copies follow their sources. Picked themselves
  they are refused like in a drag, and so are projected edges, the origin and
  the axes. A curve drawn on a copy follows it like one drawn on the
  selection: a line stretches, an arc stays round or refuses the move.
- A picked curve that ends on geometry the move cannot take (the corner of a
  polygon that stays, a pattern copy) lets go of it and gets a point of its
  own there. The dialog says so ("Accept takes the selection off Point 3.").
  A curve the drawing tools put on the origin or a projected point has its
  own point already, and the Coincident between them goes instead.
- When the point let go of has pattern copies, what was drawn on them (curves,
  polygons, constraints, dimensions, fillets, the center of a circular
  pattern) goes over to the copies of the new point. Would a move still take
  something away that it does not name, it is refused ("Line 4 needs a
  pattern copy that this move takes away. Delete it first, or tick Copy.").
- What a Fix holds (`sketch.md`) refuses the move, whether it is picked or
  would only go along ("Line 2 is fixed and holds the selection."), and so
  does a scale that would change the radius of a fixed circle. Copy leaves the
  fixed geometry where it is and works.
- A move or copy that would close a curve or loop to nothing is refused with
  the words of a dimension that does it. One that takes a point further than
  1 km from the origin, or makes a radius larger than that, is refused, unless
  the sketch reaches that far already: "This goes too far away. Type smaller
  numbers.", or with a scale "This scale takes the sketch beyond 1 km. Type a
  smaller one."

## Constraints and dimensions

- Those whose geometry all moves stay with their values. A turn removes
  Horizontal, Vertical and the X and Y distances it breaks.
- Those that reach outside the selection stay while they still hold (a
  height above the origin through a sideways move) and go when the move
  breaks them. A driven dimension stays and reads its new value.
- The dialog names what goes before Accept ("Accept removes Horizontal and
  Distance 12 mm."), at most four and then how many more.
- A scale multiplies the lengths, the lengths of spline arms, radii and labels of the dimensions whose
  geometry is all picked. Angles stay. When one of them follows an
  expression, the scale is refused with its name ("Distance 40 mm follows an
  expression. Cancel and type a plain value into it first, or tick Copy."),
  since a new value would drop the expression.
- A dimension on a point the selection lets go of scales only when it measures
  a picked curve or polygon, like the length of a picked line. Another one,
  like the size of a polygon that stays, is left alone.
- One that did not hold before the move is left alone.

A constraint holds when the largest residual the solver has for it is within
1e-7 (`operation::sketch_solve::unmet`), so the solver never moves geometry
to save one.

## Copies

A copy is plain geometry of its own, tied to nothing of the original: a
copied curve on the corner of a polygon that is not copied ends on a point of
its own. It takes along the constraints and dimensions among the picks, their
labels, driven and automatic marks, construction, polygons as polygons and a
fillet when all its corners are copied. A copied dimension with an expression
keeps the expression, in a scaled copy a length takes its scaled value
instead. What the copy cannot hold, like Horizontal after a turn, it goes
without, and the dialog says so ("The copy goes without Horizontal.").
Patterns are not copied, only the geometry picked, and a scale leaves their
spacing alone.

## How it is stored

Nothing new is saved: Accept leaves plain sketch changes
(`operation::sketch_transform::move_changes` and `copy_changes`), written
over the sketch the dialog opened on. They hold the place each point ends
at, also where an arc had to settle, so replay runs no solver for them
(`saved-format.md` section 13). A sketch with projected edges or dimensions
that follow an expression solves in the walk, as without a move. The open
dialog is session data (`TransformDraft`) and stays in the recovery file with
its draft, which is written as before while no dialog is open. The addition
raises the Part module to version 3 (`saved-format.md` section 2).

## Decisions

- One Move tool with a Copy box instead of Move and Copy tools, like Fusion.
- Scale is a field of Move, not a tool of its own: it shares the selection,
  the center and Copy, and searching for scale finds it.
- The turn runs before the shift, so the typed distances always run along
  the sketch's axes and the handles stay on the center.
- The move removes what it breaks, as Fusion and Onshape's transform do,
  instead of refusing or pulling other geometry along through constraints.
- The dialog stays in picking mode, since nothing else can be clicked.
