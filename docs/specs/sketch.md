# Sketching, constraints, dimensions, and selection for features

Scope: entering a sketch, the sketch toolbar and dialog, the constraint model
(geometry first and constraint first), the inline ruler and dimensions,
constraint glyphs, number labels and units, and face and region selection in
model mode feeding Extrude.

Builds on work in progress, not redesigned here: sketches and features are
drafts (Cancel leaves no history, one undo entry on Accept), no active tool
means Select, drawing tools deactivate after one shape, idle geometry is more
visible, sketch keyboard shortcuts, camera fit and standard views.

Replaces from the prototype (`b2.png`, `d2.png`, `h_all.png`): the `XY` `YZ`
`XZ` buttons and `Use picked face`, the unlabeled `offset distance` field,
`Finish sketch` + `Sketch 1` in the header, the always-greyed constraint row
with "Select geometry to add constraints", always-on `H`/`V` letters, the
"Click the areas to extrude: none picked yet (all regions extrude)" banner,
and value fields that show `{ depth: 30.0 }` debug text.

## 1. Entering a sketch

Flow A, pick after invoking (Fusion 360, Onshape):
1. User clicks `Sketch` in the Create group (or presses Shift+S in model mode).
2. A sketch draft is created at the timeline cursor. The Sketch dialog opens
   in "choose plane" state. Nothing is drawn yet, no camera change.
3. The viewport shows the origin frame: three translucent square planes
   (XY, XZ, YZ, 60% of the fit-view size, `ACCENT` at 15% alpha, 1 px outline,
   reaching a quarter past the model where it covers a plane's middle, so
   the plane's rim shows and picks beside the model) and the axis triad, even if origin planes are hidden. Existing datum planes
   and every planar face of visible parts are pickable. A datum competes by
   depth with an origin plane parallel to it (the datum on a tie) and wins
   over one crossing it. A click on a datum's Design tree row picks it too,
   also when the datum is hidden.
4. Hover over a plane or planar face: it fills with `ACCENT` at 30% and its
   name shows as a cursor tooltip ("XY plane", "Face of Extrude 1", "Plane 1").
   Curved faces don't highlight.
5. Click: the plane is chosen, origin planes fade out, the camera animates
   orthographically onto it (existing behavior), the dialog switches to the
   "sketching" state, the header shows the sketch toolbar. A sketch with
   nothing to frame opens at 4 px per mm, held between 100 mm and 200 mm
   across the shorter side of the free view (`framing.md`, "Sketches").
6. Esc or `Cancel` in step 2 to 4 cancels the whole sketch draft. Undo
   right after it opens the sketch again (`steps.md`, Undo).

Flow B, preselect (Notes.md "selection prior to invocation is the default"):
a planar face, plane or Datum row is selected, then `Sketch` enters step 5 directly.

Changing the plane later: the dialog's `Plane` row shows the chosen plane as a
selection chip (`selection_field`), clicking it re-enters "choose plane".
Geometry keeps its 2D coordinates on the new plane.

While the sketch waits for its plane, the first time and when it changes, the
XY, XZ and YZ buttons sit under the `Plane` field as in Datum and Image. One
does what a click on that plane in the view does, so a plane a body hides, or
one picked with the keyboard, is a press away. The button of the plane a
changed sketch sits on draws pressed. They go once the plane is chosen. On
Phone they lie in the popover of the sketch's chip, which closes with the
choice.

Sketch frames follow the standard views: X is the screen right and Y the
screen up of the view facing the sketch (XY opens as TOP, XZ as FRONT, YZ
and a +X face as RIGHT). Faces facing straight up or down keep world X as
the sketch X. Plane normals point at that view, so the XZ normal is -Y.
Only exactly horizontal faces keep world X, nearly horizontal ones follow
the side face rule and jump like the camera does (accepted for 0.1). A
plane, face extrude or joint snap picked on a flat face reads its normal
out of the material, also on revolved, mirrored and chamfered faces whose
plane axis points in. One saved before keeps the axis it read until the
face is picked again (`PlaneFrame::oriented`, `Extrude::faces_oriented`,
`Snap::oriented`, `saved-format.md` section 11). A
sketch on a model face has its origin at the world origin projected onto
the face (datums and images on a face center on the face, a hole on the
click that places it).

Offset: the dialog has one `Offset` field (0 mm by default) under `Plane`,
for every plane the sketch sits on: an origin
plane, a datum plane or a flat face. Positive moves the sketch along the
plane's normal (out of the solid for a face). It takes expressions and
parameters like every number field, and is stored as `SketchPlane::Offset`
around the plane. Enter and Tab keep a text that evaluates and leave the
field, Tab with the ring on the next control (`steps.md`, Keyboard), so
letters are shortcuts again, and a click elsewhere keeps it
too, so the sketch moves before Finish. Esc puts back the text the field
showed before typing. The offset belongs to the sketch, not to
the picked plane: picking another plane keeps it, and a face plane keeps it
when a rebuild moves the face. Setting it is one step of the sketch's own
undo history. It has no drag handle, since sketch mode looks straight onto
the plane and a handle along the normal would point at the camera.

```
choose plane                            sketching
┌ Sketch 2 ───────────────────┐        ┌ Sketch 2 ───────────────────┐
│ Pick a plane or a flat face │        │ Plane   [ XY plane      ✕ ] │
│ in the view.                │        │ Offset            [ 0 mm  ] │
│ Plane   [ Pick a plane    ] │        │ 7 sizes or places are ...   │
│                             │        │ ☐ Show all constraints      │
├──────────────┬──────────────┤        ├──────────────┬──────────────┤
│   Cancel     │   Finish     │        │   Cancel     │   Finish     │
└──────────────┴──────────────┘        └──────────────┴──────────────┘
(Finish disabled until a plane is picked)
```

The dialog uses the `extrude.png` layout: serif title, content, full-width
split `Cancel` | `Finish` footer. It sits right of the Design column, top
aligned (see design-panel.md).

## 2. Toolbar and naming

In sketch mode the history group is named `Sketch`, and these groups take the
place of the others:

| Group | Tools in order |
|---|---|
| Draw | Select (Esc), Line (L), Rect (R), Circle (C), Arc (A), Spline, Slot, Polygon, Point (N), Text |
| Modify | Trim (T), Extend (E), Offset, Construction (X), Project (P), Fillet, Chamfer, Move, Import DXF |
| Pattern | Mirror, Linear, Circular |
| Constrain | Dimension (D), then the constraints of section 3 |

- `Select` (`box_select::select_tool`) is the first button of the Draw group, and of the Create group in a Part and the Assemble group in an Assembly. It draws pressed while no tool is armed (outside a sketch: no Measure, Section panel or Insert picker open). A press on it disarms the armed tool: the sketch tool, else Measure, the Section panel (one holding changes stays open and says so like Esc) and the Insert picker. An open dialog greys it like the other tools. Its menu holds `Select` and `Box select` (checked while the next drag draws a box), which the tool gallery shows as two tiles.
- An armed tool's button (and gallery tile) draws with an `ACCENT` fill and a white glyph and label, a pressed one (Select, the Construction and Ground toggles) grey. Constrain buttons carry no mark for the selection.
- `Line` draws a chain, each click starting the next line where the last
  ended. A click on the chain's first point, or on a free end of curves
  joined to the line (drawn with other tools too), closes the loop
  (`sketch_mode::closes_loop`): the chain ends and the tool hands back to
  Select. The points that close it, from the first line on
  (`ToolState::closing`), always win:
  lengths and signs keep clear of them, and within 14 px of one, and on the
  chain's check dot, no length or sign takes the mouse or a finger
  (`icara::let_through`). A click that closes the chain drops a length being
  typed and adds no dimension, so it never moves what is drawn.
- `Spline` draws a smooth curve through the clicked points with the rules of
  `Line`, and a click on its first point closes it (`sketch-splines.md`).
- `Text` places letters on a line starting at the click and opens their
  dialog (`sketch-text.md`).
- The last point of a running Line chain or spline draws a check dot
  (`ToolState::chain_end`, a widget that lets clicks through). A click or tap that would snap onto that point (or lands on the dot with snapping off), so also a double click, or Enter ends the chain and hands back to Select, while a nearer point or a click closing the loop draws (`on_check_dot`). Its hover shows no line. Enter with only the start point placed drops it and leaves Line armed, like Esc. Done ends a running chain and the tool at once. Esc ends a running chain first and leaves Line armed, and the tool on the next press. A locked Line (section "Locking a tool") stays armed after a chain ends, also on the first Esc, and disarms on Done or the next Esc.
- A line being drawn snaps Horizontal or Vertical within 3 degrees with the
  mouse and 5 with a finger (`AxisReach` in `inference.rs`), and within
  6 px of level or upright on a short line where that is more, up to 10
  degrees. It lies level or upright and shows the sign before the click or
  the release. So four lines drawn by hand make a level rectangle, the
  closing one too. Every line a tool draws from point to point takes it,
  like a slot's axis. What goes first:
  - Snapping turned off (the held key or the dialog's checkbox) turns this
    off too.
  - An end on a circle, an edge, an axis or another curve keeps the line
    level or upright and lands where the two meet, so the start stays
    where it was placed. Where they cross at a flat angle (under about 35
    degrees), or where the line touches a circle and takes Tangent, the end
    stays where it snapped and the line takes a direction within 3 degrees
    only.
  - An end that snaps onto a point, a midpoint or a mirror image stays
    there and takes a direction within 3 degrees only, unless it closes a
    loop.
  - Parallel or perpendicular to a line it starts on, within 3 degrees,
    wins over the reach past 3 degrees.
  - A line that leaves an arc's end closer along the arc than along the
    axis keeps its angle past 3 degrees, so the arc runs on without a kink.
    An arc that itself ends within 3 degrees of the axis doesn't count.
- `Construction` (toggle, X) converts selected curves to
  construction (dashed) or back. With nothing selected it arms the next drawn
  shape as construction.
- `Move` in Modify moves, turns, scales and copies the selection
  (sketch-transform.md).
- `Project` keeps its name. Its tip says that it copies edges of the model.
- `Import DXF`, last in the Modify group, brings a drawing's lines, arcs and
  circles into the sketch (`dxf-import.md`).
- `Dimension` (D) is the first and largest button in Constrain, as in
  every industry tool (SolidWorks Smart Dimension, Fusion Sketch Dimension).
- No `Finish sketch` button and no loose sketch name in the header. The name
  lives in the dialog title ("Sketch 2"), finishing is the dialog's `Finish`
  (Enter with nothing typed stays in the sketch), abandoning is `Cancel`.
  Onshape uses the same dialog with check and cross. This follows the
  extrude.png mockup's pattern instead of Fusion's "Finish Sketch" toolbar
  button.
- Constrain buttons are never greyed just because nothing is selected. They
  are greyed only when the current selection cannot start that constraint
  (section 3).
- Degrees of freedom: dialog line `7 sizes or places are still free`
  (tooltip "The sketch can still move or resize in 7 ways. Add dimensions or
  constraints until it is fully defined"), `Fully defined, nothing can move`
  with a check, or `Over
  defined` in `DANGER` with the conflicting constraints highlighted
  (section 3, "Over defined sketches"). The suggestion bar reads the same
  line while nothing is selected.
- A sketch whose constraints take more than about a minute to solve
  (`saved-format.md` section 11) keeps its curves where they are, and the
  line reads `Too large to solve` in `DANGER` (tooltip "The curves stay
  where they are. Split the sketch into several."). Adding a constraint or
  typing a value then writes nothing and the prompt says "This sketch is too
  large to solve. Split it into several sketches.", as do the pattern,
  polygon and fillet dialogs in place of accepting. A sketch the walk solves
  again (parameters, projected edges) fails with the same line. One that
  solves but is too large to tell what is still free reads `Solved`.
- Show free: an under defined sketch offers to show what can still move,
  as a `Show what is still free` checkbox, first in the dialog's list of
  checkboxes under the degrees of freedom line (ticked while it shows,
  greyed while nothing is free), and as a `Show free` tile (eye) after
  `Finish and extrude` and `Finish` in the suggestion bar while nothing is
  selected. On
  Phone the box sits in the popover of the dialog's chip. Ticking or
  pressing it shows it:
  - The points and curves that can still move draw in `ACCENT`, curves 3 px
    wide and points as 9 px dots. Every other curve, point, projected curve
    and dimension line draws in `DISABLED_INK`. Values, glyphs, regions and
    the selection keep their look.
  - Each free point carries a mark of thin `ACCENT` arrows outlined in
    white through it in the ways it can move: one double arrow along the
    only direction left (horizontal, vertical, or slanted, like the end of a
    line turning about its other end), or arrows along both sketch axes when
    it moves freely.
  - Free points whose distances to each other are all fixed move together
    as one rigid group, like a dimensioned rectangle that floats. They carry
    no marks of their own: one mark at the middle of the group shows how the
    group moves, a circular arrow when it turns and the arrows of a point
    for where it slides (none for a group that only turns about a point).
  - The marks have a fixed size on screen, so a free point or a group too
    small to see at this zoom still shows.
  - When free geometry or its marks lie under a panel or the suggestion bar
    or out of the view, the view pans them into the free area, zooming out
    only when they do not fit at the user's zoom (`framing.md`). It never
    zooms in.
  - It stays while the user adds constraints and dimensions, drags, selects
    and undoes, so the free part shrinks as the sketch gets defined. It ends
    when the box is unticked, on the bar's `Hide free` tile (which
    replaces `Show free` while it shows), on Esc once nothing else takes Esc
    (section 3 rule 11, after the selection clears), when a drawing or
    modify tool arms, when the sketch is fully or over defined (the box
    unticks), and when the sketch closes. It is view state and never saved.
  - Only while it shows does the sketch work out how its free points move
    (the solver's null space at the solved sketch, and two more solves that
    tell real groups from points that only stay apart to first order), so
    with it off a change costs what it did before.
- Open outline (`crates/part-workspace/src/open_outline.rs`): while the
  curves enclose nothing, the dialog says above its footer "Open outline.
  Join the marked ends to extrude it.", and each end no other curve goes on
  from carries a ring. It is an info line, since a Rib,
  a Sweep path and a Contour flange take open curves.
  - It shows only once Select is armed again, so never while a chain runs or
    a tool draws, and hides its rings during a drag.
  - It takes three curves or more, or two ends that nearly meet (closer than
    a tenth of the drawing's size), so the first lines of a sketch and a
    simple path say nothing. Construction curves don't count.
  - It stays away once anything is enclosed, and in a sketch a step already
    builds from.
  - On Phone it shows under the dialog's chip, beside the view cube.
  - Meanwhile the suggestion bar of a fully defined sketch reads "Open
    outline, join the marked ends", as "Fully defined" there sounds like the
    sketch is done.
- A closed profile (curves joined end to end without a branch) that
  crosses or touches itself warns in the dialog's status block and on its
  Design tree row: "The profile crosses itself, check its dimensions." Its
  regions still build.
- A typed dimension is at most 1 km long (`ux-core.md` section 2.4.1), one a
  saved project or a changed parameter has may be longer. When the kernel can't
  make a region of the sketch at that size, or its area is too large for a
  number, the dialog's status block and the Design tree row say "The sketch is
  too large or too far from its origin to build. Undo the last change or enter
  smaller dimensions."
  Curves around no region are never too large.
- The sketch shades its closed regions while it is edited
  (`pending-nodes.md` says what shows while they are found). A sketch whose
  curves cross at more than 1500 points (`REGION_CROSSING_LIMIT`, counted
  before any region is found, an end two curves share left out) shades
  none, in or out of sketch mode. Its dialog's status block then says
  "This sketch has too many crossing curves to show its regions.", a
  region click in it picks nothing, the suggestion bar offers Finish
  without Finish and extrude, and an Extrude, Revolve or Sweep opened on
  it starts with no region picked. Finish works as always, a step built
  from the sketch still builds every region it picks
  (`background-rebuild.md`), and deleting curves until the count is back
  under the limit shades the regions again. When a picked region of such a
  step changes, its warning says "A picked region changed, so the shape
  may be wrong. Its regions can't be shown or picked while its sketch has
  this many crossing curves." with Looks right and without Pick again.
- A sketch whose curves cross at more than 20,000 points (`MAX_CROSSINGS`,
  counted the same way, about ten seconds of finding regions) builds none.
  Its row fails with "The curves of this sketch cross too often to find its
  regions. Split it into several sketches.", its curves stay visible, and a
  step built from its regions fails because they are gone.

## 3. Constraint model: both directions, one state machine

Terms: the selection S (sketch points, curves, projected edges, the origin
point and origin axes), an armed constraint A (at most one), and its pick list P.

### Constraint table

`Roles` are filled by type, so pick order matters only for Midpoint on three points.

| Constraint | Valid complete inputs | Valid partial (prefix) inputs |
|---|---|---|
| Coincident | 2 points, point + curve (becomes point on curve), or 2 circles/arcs/ellipses (becomes Concentric) | 1 point, 1 curve |
| Concentric | 2 circles/arcs/ellipses | 1 circle/arc/ellipse |
| Horizontal / Vertical | 1..n lines (applied to each), or 2 points (the line when they are its ends) | 1 point |
| Parallel / Collinear / Perpendicular | 2 lines | 1 line |
| Tangent | line + curve, or 2 curves (circles, arcs, ellipses, splines, projected curves) | 1 line, 1 curve |
| Equal | 2..n lines, or 2..n circles/arcs (one type per use) | 1 line, 1 circle/arc |
| Midpoint | point + line, or 2 points + the point between them | 1 point, 1 line, 2 points |
| Symmetric | 2 points + 1 line (mirror), or 3 lines (2 mirrored about the third) | 1 point, 2 points, 1 line, point + line, 2 lines |
| Fix | 1..n points, lines, circles, arcs and ellipses drawn in the sketch, mixed | |
| Dimension | 1 line, 1 circle/arc/ellipse, 2 points, point + line, 2 lines, 2 circles/arcs, line + circle/arc (to its center) (section 4) | 1 point |

Tangent between two circles or arcs of different size touches from inside
when one lies inside the other, or, when they share a point, when both
centers lie on the same side of it. Otherwise, and always for equal circles,
it touches from outside. Two equal arcs with their centers on the same side,
one starting where the other ends, run on around one center. The side is stored with the constraint and kept
while the geometry moves. A new Tangent uses that side even at a point
held on both rims. Older sketches keep the side their stored positions
chose at a shared point. A line tangent to a circle or arc at a point they
share keeps the side of the radius there that it runs to.

Of three lines for Symmetric the mirror is the one axis or construction
line among them, else the last pick, as in Fusion. The ends of the other two
mirror onto the nearer ends of each other, and two lines sharing an end keep
that end on the mirror line. A mirror line through a picked point (its end,
or a point held on it) is refused, naming the point: "Point 2 is on the
mirror line and can only mirror onto itself".

With three points for Midpoint the point picked last is the point between
(`SketchConstraint::MidpointBetween`, the line's Midpoint when the two end
one line), so two opposite corners of a rectangle and the origin center it
on the origin.
From a selection it is the point selected last, and the bar's tile names it
(`Midpoint at origin`).

Horizontal and Vertical need 1 line or 2 points, Fix 1 pick, Midpoint 2 or 3, Symmetric 3, all others 2. Equal and
Horizontal/Vertical accept more than the minimum when geometry comes first
(Fusion applies Horizontal to every selected line), and so does Fix.

### Collinear

Collinear (`SketchConstraint::Collinear`) puts two lines on one endless line.
They still slide along it, turn with it and keep their own lengths. One of
the two may be an axis or a projected edge.

- It takes a line's direction and its place across it. Lines whose
  directions already agree (two Horizontal ones, sides of two rectangles)
  take it for the place alone, lines that already touch at a point (an end
  in common, an end on the other line) for the direction alone. Neither
  counts as over defined, also when the lines only meet or line up after it.
- Lines the other constraints already put on one line refuse it with
  "Already collinear", and Parallel on two Collinear lines says "Already
  parallel".
- Drawing and dragging never add it (`drag-constrain.md` section 1).

### Fix

Fix (`SketchConstraint::Fix`) holds geometry where it lies when it is
added: a point its position, a line its two ends, a circle its center and
radius, an arc its center and two ends. A line or arc with both ends held can't
grow along itself either, unlike in SolidWorks. Only an edit of what makes
the curve still changes it: a sketch fillet's radius, a pattern's spacing, a
polygon's number of sides.

- A fixed spline holds its points and both sides of its arms, so nothing of it
  counts as free, and a dimension on an arm takes no other length.
- One Fix per pick, named by it: a fixed line has one glyph, not one per
  end. Points of a picked curve get none of their own. The origin, the
  axes and projected geometry already hold still and are no valid pick.
- Fixed geometry counts as defined: it takes its freedom out of the count
  and shows in `INK`.
- Pressing Fix, or picking with Fix armed, on geometry that all has its own
  Fix lets go of it, one undo step. The suggestion bar calls it `Unfix`
  then. When only some of it has, the rest is fixed too. A point only held
  through a fixed curve says "Already fixed".
- Fix never over defines a sketch: a line dimensioned or made Horizontal
  before takes one and keeps both, and defined geometry takes one so it
  stays when its dimensions go. Rule 17 doesn't apply to it. Only a sketch
  that is over defined already refuses it.
- A constraint or dimension that would move fixed geometry is refused by
  rule 16, which names the Fix ("conflicts with Fix 1"). A dimension placed
  on fixed geometry becomes driven, like on any defined geometry, and one
  that drove it before takes no other value ("The other constraints can't
  reach this value"). A parameter that changes such a dimension fails the
  step: the geometry stays, the dimension and the Fix show in `DANGER`.
- A drag doesn't move fixed geometry (`drag-constrain.md` section 1).
- Trim keeps what is left of a fixed curve fixed, both pieces when it
  splits it. Extend moves the end and holds it where it lands. A sketch
  fillet or chamfer at the end of a fixed line cuts it back, and the Fix
  holds the corner it cut, so the size can still change.
- Projects saved before Fix may hold points fixed by `SetPointFixed`, which
  no tool writes. They show, count, conflict and let go as a Fix of that
  point (`Sketch::with_anchors_as_fixes`).

### Rules

Geometry first (S non-empty, no tool armed):
1. Each Constrain button is evaluated against S: complete or prefix means
   enabled, anything else means
   disabled with a tooltip naming what it needs ("Perpendicular needs two
   lines"). A selection with more or other entities than the table allows is
   invalid, never silently trimmed.
2. Click an enabled button with complete S: the constraint is created
   immediately (one undo entry), S is cleared, no tool stays armed.
   Dimension with a complete S goes straight to placement (section 4).
3. Click with prefix S: A is armed, P starts as S, S is cleared, and the
   prompt shows what is left ("Perpendicular: pick a second line").
   Continue as in constraint first.

Constraint first (S empty):
4. Click a Constrain button: A is armed (button shows pressed), P is empty,
   prompt shows the first need ("Perpendicular: pick a line").
5. While armed, hover only highlights entities that keep P a valid prefix or
   complete it. Others get no highlight.
6. Click a valid entity: it joins P (shown in the selection color, and as a
   numbered chip in the suggestion bar). Click an entity already in P: removes
   it from P.
7. Click an invalid entity: ignored, the prompt blinks once.
8. Click empty canvas: no change (P is kept), so a sloppy click never loses
   picks. The one exception is placing a Dimension (section 4).
9. When P becomes complete, the constraint is created (one undo entry), P is
   cleared and A disarms. It does not stay armed. Sticky tools feel
   janky, and this matches the drawing tools deactivating after one shape.
   Dimension armed with S empty is the exception and stays armed (section 4).
   When the sketch refuses the constraint (rules 16 and 17, a collapse or a
   point on its own mirror line), nothing is written, A stays armed and P
   keeps its picks before the last one.
10. Horizontal/Vertical/Equal with constraint first complete at the minimum
    (1 line or 2 points, 2 entities). Multi-entity use is a geometry-first feature.

Both directions:
11. Esc: if P is non-empty, clears P and keeps A armed. A second Esc disarms A.
    With nothing armed, Esc clears S. (Onshape two-step Esc.)
12. Clicking another Constrain button while armed re-evaluates P against the
    new constraint: if P is a valid prefix or complete for it, it carries over
    (and applies immediately if complete), otherwise P clears.
13. Clicking a Draw tool while armed disarms A and clears P.
14. Undo while armed: disarms A, clears P, then undoes the last draft step.
15. No state creates a partial constraint in the document. Only complete
    inputs write anything. Therefore geometry first and constraint first
    produce identical results for the same entities, in any order.
16. If a new constraint would over define the sketch, nothing is written,
    the conflicting constraints flash in `DANGER` for 4 s and the prompt says
    "This conflicts with Perpendicular 2. Change or remove a conflicting constraint first."
17. Redundant constraints (already implied, like Horizontal on a line that is
    already Horizontal) are not added. The prompt says "Already horizontal",
    unless automatic constraints imply it: they become user constraints and
    the prompt names what it kept, "Horizontal kept" (also after Parallel on
    two lines held by automatic Horizontals). Of several constraints added at once
    (Horizontal on several lines, Symmetric of two lines), those already
    implied are left out (`sketch_solve::taking_freedom`).
18. A constraint or dimension value whose solved sketch shrinks a line to
    zero length, a circle or arc to zero radius, or a closed loop of drawn
    lines to zero area is refused, and the prompt names it: "That would
    collapse Line 3", or "That would collapse the region inside Line 1,
    Line 2 and Line 3" (`Sketch::new_collapse`). Only collapses the sketch
    did not have before count, so Horizontal then Vertical on one line or
    equal distances of both rectangle sides to an axis change nothing.

### Over defined sketches

Rule 16 keeps new constraints from over defining a sketch, but a typed
value, a parameter or the model under a projected edge can still leave
constraints that contradict each other (the sketch no longer solves) or
repeat each other (one follows from the others). The sketch then names
the constraints that cause it, so nobody searches the whole sketch.

If following a parameter or a projected edge would leave a drawn circle
without a radius, or with a negative one, the sketch fails to solve. Its
stored circles stay visible and their driven diameters keep measuring those
circles. Deleting the parameter with its value keeps the error. A circle a
saved sketch had lost that way before doesn't count.

19. The conflicting constraints are the constraints whose removal alone
    makes the sketch solve without repeats, like SolidWorks' conflicting
    relations. A rectangle whose top side repeats its width names both
    widths and the two verticals between them, a triangle dimensioned on
    all three sides with a 30 degree angle its lengths don't allow names
    the angle and the lengths, not the Horizontal or the Coincident that
    place it. Only the constraints the failed solve leaves its gap on, or
    whose equations repeat each other, are tried first, so one the failed
    solve still meets may go unnamed: a Horizontal that helps only by
    letting the longer side tilt, or one of that triangle's lengths at
    some sizes. When no single removal is enough (two separate conflicts),
    every conflict names a smallest set of its own, each of whose
    constraints resolves that conflict. Such a set keeps user constraints
    over automatic ones and newer over older ones. Driven dimensions never
    conflict. Each group of geometry sharing no free variable is searched
    on its own, from where the solve stalled. When no single removal
    solves from there, the group is tried again from where its geometry
    lies, moved a little: a stall can shrink a line to a point (Vertical
    on a line held at an angle) or stop where a constraint has no slope
    (Perpendicular on two lines held Parallel lying exactly parallel). A
    removal whose steps shrink a line that a Parallel, Perpendicular,
    Angle, Tangent, Symmetric or point on line reads to a point is
    tried again with steps that keep those lines' directions, so the line
    turns instead, and a removal that still leaves such a line shrunk
    counts as not resolving the conflict: with two lines held Parallel,
    one of them at 80° to the Y axis and tangent to a circle, Vertical on
    that line names Angle 80°, not the Tangent. A constraint whose removal
    the solver still can't solve from either place counts as not
    resolving the conflict too, so Vertical on such a line can name
    Parallel 1 beside Angle 80° at some positions of the lines. The
    search has a fixed amount of solver work (`WORK_BUDGET` in
    `conflicts.rs`), so a large sketch may name only some of its
    conflicting constraints, or none. A Tangent touching through a
    Coincident, Point on curve or Midpoint the search leaves out takes the
    form it has without it (`sketch_solver::Swap`). The search
    (`SketchDefinition::conflicts`, `System::conflicts`) runs once per
    sketch state, in the viewport's `SketchDefinitionNode`.
20. Their glyphs show in `DANGER` without hover and with `Show all
    constraints` off, their dimension values draw as pills outlined and
    lettered in `DANGER`, and the curves they hold draw in `DANGER`.
21. The sketch dialog's status block says "These constraints conflict.
    Change or remove one." with one `DANGER` pill per
    conflicting constraint, named "Vertical 2" or, for a dimension, by its
    kind and value as its pill shows it ("Distance 20 mm"). Hovering a pill
    highlights its geometry like hovering its glyph. Clicking a constraint
    selects it like a click on its glyph, with its Remove beside the glyph,
    clicking a dimension opens its value like a click on its pill. The line
    replaces the walk's "don't solve with these dimension values" error,
    its error for projected geometry and its error for constraints that
    contradict each other after a merge, which say the same. When an edit
    that arrived while the sketch was open leaves it like that, the first
    Finish shows this and keeps the sketch open (`saved-format.md`
    section 8). Deleting a parameter one of the dimensions reads puts the
    parameter's value in its place and keeps the walk's error on the step
    until the sketch solves again (`saved-format.md` section 13).
22. Rule 16 names the constraints a refused one conflicts with by the same
    rule 19 and the same names: "This conflicts with Distance 20 mm, Vertical 2.
    Change or remove a conflicting constraint first."
    Only the geometry the
    refused constraint joins through constraints is searched, so a repeat
    elsewhere in the sketch (a Horizontal on a line whose ends are also
    Symmetric about the Y axis) is not named. Their glyphs and pills flash
    in `DANGER` with the notice, which shows for 4 s, and each glyph
    carries its name from the notice beside it.

### What an edit takes along

Deleting or editing something can take more with it: the pattern turned
about the center of a deleted arc, the dimension on a deleted line, the
polygon centered on a pattern's copy. A notice names what went that the user
didn't pick, and one Undo brings everything back.

| Edit | Notice |
| --- | --- |
| Delete, or `✕` beside a glyph | "Deleting Fillet 1 removed Circular pattern 1" |
| Delete of several things | "Deleting the selection removed Mirror 1" |
| Trim | "Trim removed Mirror 1" |
| Accept of the Fillet, Chamfer, Pattern or Offset dialog | "Fillet 1 removed Circular pattern 1" |
| Take control of a fillet or chamfer | "Taking control of Fillet 1 removed Circular pattern 1" |
| Accept or Take control in the Polygon dialog | what the dialog warned about before (`sketch-polygons.md`) |

- It names patterns, mirrors and offsets first, then polygons, fillets and
  chamfers, drawn curves, and dimensions last: "Deleting Line 1 removed
  Mirror 1 and Distance 50 mm". Up to four names are listed. Past four it
  lists three and counts the rest: "Mirror 1, Mirror 2, Mirror 3 and 2 more".
- Copies are not named, only their pattern. A pattern or fillet that keeps
  some of its curves or corners stays and is not named.
- A constraint without a value goes with its deleted curve without a word.
  Trim, the dialogs and deleting a fillet name it too, since there its curve
  often stays. Automatic constraints and Coincident are never named.
- When Delete also says why it took a whole polygon or left copies alone,
  that follows: "Deleting Polygon 1 removed Mirror 1. Take control in its
  dialog first to delete single sides."
- Deleting a projected edge names a mirror about it the same way, also with
  Delete on the sketch's line for its lost projections.

## 4. The ruler and dimensions

Goal: selecting anything dimensionable shows a measurement you
can turn into a dimension in one step. Closest conventions: Shapr3D shows the
measurement on selection, Fusion and SolidWorks infer the dimension type from
the picked entities.

Ruler (measurement, not yet a constraint):
- Appears whenever S in select mode is dimensionable, next to the geometry:
  1 line: length. 1 circle: diameter. 1 arc: radius. 2 points or point + line:
  distance. 2 parallel lines: distance. 2 non-parallel lines: the angle of
  the corner they show, between the rays from where they meet toward each
  line. Point + circle: center distance. 2 circles or arcs: center distance.
  Line + circle or arc: distance from the line to the center.
- Drawn as a dimension in `DISABLED_INK`, dashed extension lines, value with
  unit ("42.50 mm", "30°", "⌀ 20.00 mm"), and a `+` affordance right of the
  value. No ruler for other selections (3+ entities, a constraint glyph).
- Driven entities that already have a dimension of that kind show no ruler.

Converting:
1. Click the ruler value, or press D or Enter with the ruler shown.
2. The ruler becomes a dimension in `INK` with an inline `value_field` over the
   value, prefilled with the measured value, text selected, unit shown.
3. Type a value (unit optional, `mm` default, `in` converts) and press Enter
   or click away: the dimension drives the geometry (one undo entry). Text
   the field can't read keeps it open with its error on Enter, on a click
   away (also a click on another dimension's value or placing a new
   dimension), on a toolbar tool and on changing the plane, until it reads
   or Esc, Undo, Cancel, Delete dimension or deleting what it measures
   closes it. The field keeps the keyboard through such a click, so the
   next keys still type into it, and a tool or constraint pressed in the
   toolbar, the tool gallery or the suggestion bar, a tool's key and Box
   select do nothing until the field reads. With text the field reads,
   such a press commits it like a click away and then runs, a constraint,
   Construction, a pattern, Fillet or Chamfer on the selection the value
   measured. Every Finish is disabled meanwhile.
4. Esc during step 2 or 3: no dimension is created, the ruler returns.
5. A distance between two points that are not the ends of one line
   measures the way its value is placed (`DistanceAxis::placed`), live
   while placing and dragging: above or below both points horizontally,
   beside both vertically, elsewhere straight. Turning a plain value keeps
   the geometry and takes the value it measures along the new axis. A value
   bound to a parameter keeps its expression, so the geometry follows the
   parameter along the new axis.

Dimension tool (constraint first): D with S empty arms Dimension. Picks follow
section 3 rules, except that completion happens at placement: after the first
complete input the ruler attaches to the cursor (SolidWorks and Fusion
placement), with its value and unit at the cursor, measured the way a value
placed there measures. The value lets the placing click through. Clicking
another valid entity instead upgrades it (line length becomes line to point
distance), also when the sketch already defines the upgraded dimension (a
horizontal line and the Y axis make 90°): placing that one adds it driven
(`drag-constrain.md` section 6), never refused. Clicking empty canvas places
it and opens the field (step 2). The tool stays armed with P empty after each
placement, like Fusion's Sketch Dimension and SolidWorks' Smart Dimension, so
the next pick starts the next dimension and a click on it commits the open
field. Esc while
a dimension waits for its placement or its value cancels that dimension and
keeps Dimension armed, the next Esc disarms it. Another tool, D again or
Finish end it too. A Dimension started from a complete S (rule 2: D, the
Dimension button or the suggestion bar's dimension tiles) returns to Select
once placed, like the other geometry first constraints.

Existing dimensions: always visible while in sketch mode. Dragging the
value moves it and stores where it was dropped, as one undo step, and from
then on it stays there. A press and release in place opens its value.
While a dialog of the sketch is open neither does (`sketch-patterns.md`
section 4). While a drawing tool is armed, a value (an offset's too) lets
presses and hover through (`icara::passive_pill`), so a click on it places
the shape's next point, and it opens again with Select.
Delete removes a selected one. Over-defining dimensions follow
rule 16. A typed value, also one typed while the dimension is created or read
from a parameter, moves the geometry to the nearest shape, unless that fails
to solve or turns a line more than 45 degrees: then lines keep their direction
and length and circles and arcs their radius as far as the constraints allow,
when that turns fewer lines, like in Fusion (`solve_typed`), so a typed
radius resizes a tangent chain and its lines follow. A dimension an
expression sets (a parameter, `d/2`) reads "fx: 20 mm", like Fusion, and a
driven one shows its measured value in parentheses (`drag-constrain.md`
section 6). When the curves a typed value
moved leave the free part of the view, the view zooms out until they fit,
holding the point that moved least still on screen, or zooming about the
free part's center when that point lies so near its edge that holding it
would zoom out more than 1.5 times as far. It never zooms in and
never moves for a change that stays in view. A point the value moves by
less than half a pixel counts as unchanged, so accepting a measured value
as it is leaves the view alone even when the curves it holds already
reach past the free part of the view. A parameter never moves the
view.

Placing values (`dimension_layout::layout`), the dimension values first
and then the distance values of the sketch's offsets:
- Each value takes the first of a few spots, in constraint order, whose
  pill overlaps no other value and no curve, with no curve crossing a
  length's dimension line between its extension lines, and never one under a
  floating panel, the suggestion bar or outside the view when another spot
  is clear of them. Without a clear spot its dimension line is crossed
  before its pill lies on a curve, its pill lies on a curve before a letter
  of a text and on a letter before it covers another value, so a value beside
  a line through the middle of what it measures never sits on that line
  while a spot beside it is free. Values left on another value take their
  spots first in a second try.
- Of values left lying on each other a press takes the one drawn on top, a
  finger's like the mouse's.
- The value of a length's ruler or of a new length being typed takes the
  other side of its span when its usual spot lies under more panels and
  values, under as many while its pill lies on more curves, or on as many
  while more curves cross its dimension line between the extension lines,
  so the ruler of a
  triangle's base sits below the base and not across the long side, like
  the value committed from it. It moves out
  until its pill, at the size it draws, clears the span by a curve's pick
  distance, so the second click of a double click on a steep line never
  lands on it (`dimension_layout::ruler_spot`), also a vertical line being
  drawn. The value of a circle's or an arc's ruler sits outside its rim,
  its radial line run on to it. These values and the live values of a
  shape being drawn, also the joined value of a small rectangle, count the
  values of the sketch's dimensions as covered, so they never hide one
  (`dimension_layout::value_boxes`).
- A value keeps its spot while the view moves, until a panel, another
  value or a curve covers it, it reaches the view's edge or another free
  spot has fewer curves crossing its dimension line
  (`Tools::dimension_spots`).
- A value's pill never wraps its text: one reaching past the right or
  bottom edge of the view sits against it, also one dragged there, and
  one the suggestion bar would cover sits on top of the bar, with its
  lines run to it there (`viewport/value_floor.rs`), also while it is
  typed, its shape is being drawn or a selection offers it. An angle's arc keeps the size its value
  was placed at.
  Open point: dimension values the bar lifts each move on their own, so
  two placed above each other under it land on one spot.
- The creation click of a length only picks the side and distance of its
  line, and its value slides along that line, at least three pill widths,
  so a short length's value moves clear of its neighbours with its line
  run on to it.
- Constraint glyphs and the tip of what the next drawing click adds step
  away from the pills, the tip also from the live values of the shape
  being drawn.
- A length's line runs through its value and a radial line points at it,
  so a value past an end of the line or outside the circle has the line
  run on to it (`Ruler::run_on`). An angle's value sits on the middle of
  its arc. A new angle against a sketch axis takes the corner on the
  line's side of where they meet, its arc as far out as the line's middle
  (`ruler::angle_lines`).

### The first dimension scales the sketch

Goal from the owner: a sketch drawn at whatever size the screen gave keeps
its shape when its first dimension is typed, instead of one line stretching
off screen. Fusion has this as its "Scale entire sketch on first
dimension" preference ([Autodesk support][fusion-option]), and SolidWorks
scales all sketch entities uniformly on the first dimension
([SolidWorks help][sw-proportion]).

What the user does: draws a rough profile, then adds its first length,
distance or radius dimension (from the ruler's `+`, D or the Dimension
tool) and types a value, also an expression reading a parameter.

What they see: every curve of the sketch grows or shrinks by the same
factor about the sketch origin, so the new dimension holds its value and
the shape stays as drawn. Points on the origin or the X and Y axes stay on
them, and the value of the new dimension sits where it was placed, scaled
with the sketch. The height of a text grows along, unless a formula holds it.
No notice shows.

When it scales, all of these hold:
- The new dimension is a length: a distance, a point to line distance, a
  radius or a diameter. An angle never scales, since it keeps every size.
- The sketch has no driving length dimension yet, and no sketch fillet or
  chamfer, which holds its size as one. Driven dimensions and angles fix
  no size, so they don't count, and the values of driven ones move with
  the sketch.
- Nothing else fixes the sketch's size: no projected model vertex or edge
  (also not one the new dimension itself picks), no Fix, no linear
  pattern and no offset, whose spacing and distance are lengths.
- No DXF drawing was imported into the sketch. A drawing has its real size
  (`dxf-import.md`), so a dimension beside it moves only what it measures,
  also on curves drawn before the import.
- The part has no body yet: no earlier step built geometry, and the sketch
  does not lie on a face or a plane offset from one.
- No reference image lies on the sketch's plane. The image never scales
  along.
- The geometry measures more than zero along the new dimension.
- The value was typed: accepting the prefilled measured value unchanged
  (Enter, a click away, a new selection) keeps the sketch as drawn. The
  dimension then holds the measured value itself, which the field shows
  rounded.

Otherwise the typed value solves as above, keeping the nearest shape.

What is stored: nothing new for the scale. It is the moved points and
changed circle radii and text heights, in the same undo step as the
dimension, so one Undo takes both back. An import stores that the sketch
keeps its size (`Sketch::real_size`, set by `SketchChange::KeepSize`).

Camera: like after every typed value (above), the view zooms out when the
scaled curves leave the free part of the view, holding the point that
moved least (the one nearest the sketch origin) still on screen, and
stays put when the sketch shrinks or stays in view. In Fusion the view
fits after the first dimension only when the sketch left it
([Autodesk forum][fusion-fit]).

Left out: a preference to turn the scaling off (Fusion has one),
scaling on a later edit of the first dimension's value, and the sizes
typed while drawing a shape, which draw it at that size and so need no
scale. Those sizes become driving dimensions (section 9), so a sketch
started with a typed size keeps its size from then on.

[fusion-option]: https://www.autodesk.com/support/technical/article/caas/sfdcarticles/sfdcarticles/How-to-enable-Scale-Entire-Sketch-on-First-Dimension-option-in-Autodesk-Fusion.html
[sw-proportion]: https://help.solidworks.com/2016/English/SolidWorks/sldworks/c_maintain_proportion.htm
[fusion-fit]: https://forums.autodesk.com/t5/fusion-support-forum/no-auto-fit-after-first-dimension/m-p/10353187

## 5. Constraint glyphs

Complaint: glyphs are always visible and not connected to what they
constrain. Convention chosen: Onshape (glyphs appear with the geometry they
belong to) plus Fusion's "Show constraints" toggle.

Visibility:
- Default: a glyph is drawn only when one of its entities is hovered or
  selected, or the glyph itself is hovered or selected.
- `Show all constraints` checkbox in the Sketch dialog (shortcut Shift+C)
  shows every glyph at all times. Remembered per user.
- Dimensions are always visible (they are design intent, not decoration).
- Coincident points show no glyph, except for an automatic Coincident, which
  needs one to be kept by (`drag-constrain.md` section 4). They render as a
  filled dot, free endpoints as hollow dots.

Placement: 24 x 18 px glyph plates (16 px icons) in one row per element
(`⊥ ∥ =`), along the curve and 10 px clear of it, so clear of its points too.
Pair glyphs (Parallel, Collinear, Perpendicular, Equal, Tangent, Concentric,
Symmetric) appear on each of their entities.
- A row never jumps: its place follows from the curves of the sketch, the zoom,
  how many glyphs it has and the dimension values, never from which other
  glyphs there are or show.
- A line's row sits at its middle, that of a steep line up to a third from its upper end,
  above the line or right of an upright one. It takes the other side, or a
  quarter of the line, where the usual spot has less than 60 % of the best
  room. The room of a spot is the largest circle that touches the curve there
  and crosses no other curve, at most as wide as the line, so it doesn't depend on the zoom.
- A circle's row lies outside the rim at the upper left, an arc's outside its
  middle, or at another place of the rim or inside by the same rule.
- In a narrow gap between curves a row sits closer to its own, down to 3 px, so in a small
  rectangle the icons of two sides don't join to look like another.
- The row of an axis starts 44 px from the origin, clear of the other axis.
- The glyphs of a point start at its upper right, or in the quarter around it
  farthest from its curves and from the rows of its lines. Points at one place share a row.
- A row a dimension value covers takes its next best spot. The ruler of the
  selection keeps off the rows itself and takes the other side of its line.
- In a dense sketch glyphs of different curves can still overlap: rather that
  than glyphs that jump or lie far from their curve. A selected glyph and
  those of the hovered or selected element lie on top, and a click takes the
  glyph drawn there.
- Without `Show all constraints` the glyphs of the hovered element stay while
  the cursor is within 24 px of one of them, and the whole row stays beside a selected glyph.
- Under touch density the glyphs of a row lie farther apart, so a finger's
  44 px reach never takes the next glyph of the row, and farther from the
  curve, so where there is room the reach ends before it. In a narrow gap it
  covers the curve too. A tap on a glyph or a value takes that one, also
  within reach of another glyph.
- The buttons and the refusal's name beside a glyph start past the glyphs of
  its row on the same height.

Glyphs: Horizontal `⎯`, Vertical `|`, Parallel `∥`, Collinear two bars on one line, Perpendicular `⊥`,
Tangent `⌒`, Concentric `◎`, Equal `=`, Midpoint `△` over a dot, Symmetric `⇹`, Point on curve
`•` on the curve, Fix a padlock. Existing `glyph_button` look (no chrome until hovered).

Interaction:
- Hover a glyph: its constrained entities highlight in `ACCENT`, the partner
  glyph on the other entity highlights too, and a tooltip names it
  ("Perpendicular: Line 3, Line 7").
- Click a glyph: selects the constraint (plate gets `ACTIVE_FILL` and outline).
  It does not select geometry. One constraint is selected at a time, and a
  second click on its glyph lets go of it.
- A selected glyph shows its actions beside it: `✕` deletes a constraint,
  `Keep` and `Remove` go with an automatic one (`drag-constrain.md` section
  4), `Edit` with a pattern's, `Edit` and `Take control` with a fillet's or
  chamfer's.
- Delete or Backspace deletes the selected constraint and geometry together
  (one undo entry).
- Selected constraints do not stay selected after the next click elsewhere
  (fixes "it stays selected").

Geometry state colors (SolidWorks and Fusion convention): under-defined curves
`ACCENT`-blue, fully defined curves `INK`, over-defined curves `DANGER`,
construction curves dashed, also where a finished sketch shows outside
sketch mode. Line widths and point sizes come from the
in-progress visibility work.

## 6. Labels and units for every number

Rule: no number appears without a label and a unit, before, during and after
editing.

- Every numeric input is a `value_field`: label left ("Depth", "Offset",
  "Angle", "Thickness", "Diameter"), field right, unit shown as a grey
  suffix inside the field ("10 mm", "360 °"). The placeholder never replaces
  the label. The label keeps its full width: on a line too narrow for both,
  the field narrows, down to room for a few digits, and a longer label runs
  under it.
- After commit the field keeps showing the value with its unit. No
  "Extent: Blind { depth: 30.0 }" style text anywhere.
- Accepted input: a number, a number with a unit (`10`, `10mm`, `1 in`,
  `45deg`), a fraction (below) and expressions. Invalid input gives the field a `DANGER`
  outline and a one-line hint below it. Accept is disabled while invalid.
- Numbers show and are read in the document's units, millimeters and degrees
  at first (`design-panel.md`, Units of a document). Trailing zeros are
  trimmed ("10 mm", "12.5 mm").
- Fractions, in every number field and Parameters row:
  - `1/2 in`, `3/8 in` or `10/2 mm` is that part of the unit: half an inch.
    A whole number may stand before it: `1 1/2 in` is 1.5 in. Without a unit
    `1 1/2` is 1.5 of the document's unit.
  - `"` means inches: `2"`, `1/2"`, `1 1/2"`. The curly quote a phone types
    and the double prime count too.
  - The unit belongs to the fraction only where a term starts, so
    `width + 1/2 in` adds half an inch. After a `*` or `/` it belongs to the
    last number, as it always did: `width/1/2 in` divides by 2 in. Where
    that gives no length, like `2 * 1/2 in` or `n / 2 in`, the field says
    "Put the unit on the whole value, like (10 / 2) mm.".
  - The fraction after a whole number is below 1 and has whole numbers:
    `1 3/2 in` is refused as a typing error.
  - A step number keeps its size and not the text, so 1/16 in reads
    "0.0625 in" afterwards. A row and a formula keep the text.
- Lengths in inches show 4 decimals, so 1/16 in reads "0.0625" and 1/32 in
  "0.0313". Centimeters show 3, meters 5 and millimeters 2. No fractions are
  shown: 10 mm is none, and a rounded one would hide that.
- Viewport: when a feature has a drag handle (extrude arrow), the value label
  rides next to the handle with its unit (Fusion).
- A sketch dimension's value field reads what it measures while it is typed
  into: `Length`, `Diameter`, `Radius` or `Angle`, like the pill's mark.
  It keeps its width with its buttons inside the view, against the right
  edge where it would reach past it, its first line above the bottom edge
  and the suggestion bar.
- Hole and Pattern fields in `h_all.png` split into separate labeled fields:
  `Diameter`, `Count`, `Spacing`, never "diameter or x,y;x,y".

## 7. Selection in model mode, feeding Extrude

Pickable outside sketch mode with no tool armed: faces (ray pick), edges
(12 px band, existing), and closed sketch regions of visible sketches.

- Hover: a face tints, a sketch region tints its interior and an edge
  thickens. No tip names them outside a field that picks.
- A click adds to the selection or takes out what it already holds, a click
  on empty canvas clears it and so does Esc (`picking.md`).
- Regions win over faces when coplanar and the sketch is visible (Fusion
  "profile" priority).
- A sketch with too many crossing curves (section 2) offers no region, and
  while a field picks regions its dialog's status block names it: "Sketch 2
  has too many crossing curves to show its regions."

Extrude flow A, selection first:
1. Select one or more regions and/or planar faces, click `Extrude` or press
   E outside a sketch (`ux-core.md` 5.3.2).
2. Draft opens with `Profiles: 2 selected` filled, preview visible
   immediately at the default depth, depth arrow handle shown.

Extrude flow B, tool first:
1. Click `Extrude` with nothing selected. The dialog opens with the
   `Profiles` selection field active (outlined in `ACCENT`, prompt "Pick
   regions or flat faces"). No preview, Accept disabled. There is no "all
   regions" default.
2. Each click on a region or planar face toggles it in the field. Preview
   updates live. Taking the only face of a part without a sketch away says
   "Pick a sketch region or a face to extrude."
3. Clicking another field (for example `End face` for the extent To face) makes it
   the active field. Picks go to the active field only, and a field that
   holds several picks adds to them when it becomes active again. A field
   that holds one pick (`End face`) ends picking once a click fills it, so
   the preview shows.

```
┌ Extrude ─────────────────────────┐
│ Profiles  [ 2 selected       ✕ ] │  active field outlined
│ Extent    [Distance|Symmetric|All|To face|To next]
│ Depth     [ 10 mm       ] [Flip] │
│ Taper angle            [ 0 deg ] │
│ Operation [Add|Subtract|New body]│
├────────────────┬─────────────────┤
│    Cancel      │     Accept      │
└────────────────┴─────────────────┘
```

- Picking the region between two nested circles leaves the inner disk out,
  even where the gap is smaller than the distance from the drawn chords to
  the rim. Picking both regions fills the disk too.
- The bottom sheet opens through Operation so the direction, taper and
  choice of Add, Subtract or New body show together where space allows.
- An extrude's depth is signed along the profile normal: outward for
  faces, the sketch plane's normal for sketches. Until Add, Subtract or New
  body is picked, a negative depth subtracts and a positive one adds
  (`Extrude::mode`). A picked mode stays. In the dialog of a new Distance
  extrude the body decides too: a negative depth whose cut removes nothing
  becomes an Add, and after a Flip or a drag of the depth an add that lies in
  the body becomes a Subtract (`StepTool::mode_turned`), so a sketch below a
  body, whose normal runs into it, adds downward and cuts upward. That is
  part of the same undo step, and an Accept pressed before the build that
  decides it waits for it. A negative depth adds while the
  part has no body yet, and a depth that leaves Distance or Symmetric or
  reads a parameter keeps the mode it has then.
- Flip (beside Depth, for Distance and To next, greyed for Symmetric and
  All) runs the extrude the other way. For Distance it is pressed while the
  depth is negative, by the value it has now when it reads a parameter, and
  negates the depth, or the expression it reads. Another extent keeps that
  expression, so a flipped Distance chosen again after To next still runs
  the other way. Until a mode is picked, the mode follows the new sign like
  in Fusion, so a Flip into the body cuts and a Flip out of it adds.
  Picking Add or Subtract keeps the depth's direction, except for a
  Distance cut of a new step:
- Picking Subtract for a new step whose Distance runs away from the body,
  like a sketch on a face extruded outward, turns the depth around into the
  body, as part of the same undo step, when the cut removes nothing as it
  runs and removes something the other way (`StepTool::may_turn_cut`). Flip
  then shows pressed. A depth typed without a minus after that runs into the
  body too, picking Add or New body turns the depth back out, and an Accept
  pressed before the build of the cut lands waits for it. Once the user
  pressed Flip, or dragged the depth of a cut, the depth stays as it is, and
  so does the depth of a step opened again.
- Flip on To next is pressed while the extrude runs against the profile
  normal, also when it found the body there without a press. A press looks
  the other way first, so a sketch between two walls reaches either, and
  leaves Operation as it is. Pressing To next again keeps the side, and
  choosing another extent drops it. When the other way has no body, or only
  part of the profile meets it, a press leaves the extrude where it is and
  an info line says so until the next change, "The profile meets no body the
  other way, so Flip changes nothing." or "Part of the profile misses the
  body the other way, so Flip changes nothing."
- Taper angle leans every side of a Distance extrude by the same angle
  from its depth, -89 to 89 deg and 0 at first. Like a Sweep's and as in
  Fusion, a positive angle widens the solid away from the sketch and a
  negative one narrows it, a hole in the profile the other way round. A
  Draft counts the other way, its positive angle narrows the body along the
  pull. The profile keeps its size on the sketch plane, whichever way the
  depth runs. The other extents don't taper: the field stays in place,
  greyed as "Distance only", and the angle comes back with Distance. An
  angle below about 0.006 deg leaves the sides straight, since the kernel
  tilts by no less.
- Touching regions of a sketch taper as one. Picked faces taper one by one,
  also two flush faces side by side, so a negative angle leaves a notch
  between them.
- The taper tilts the sides with the builder of the Draft step
  (`draft.md`), so they keep their names and later steps their picks. "The
  sides can't taper this far. Try an angle between 0 and -18 deg." names an
  angle that builds for every region or face of the step, and "A side along
  a free form curve can't taper. Set the taper angle to 0, or draw the
  profile with lines and arcs." comes up for a projected free form curve.
  It has no drag handle.
- To face ends on the plane of a flat End face or of a datum plane picked
  into the End face field, and on the face itself when it is curved. A
  flat End face's plane and a datum's plane are unbounded, so the profile
  reaches them wherever they lie, ahead of the sketch plane or behind it.
  A plane that lies as far from every point of the profile, within
  0.0000001 mm, counts as parallel and ends the extrude flat at that
  distance. A tilted plane ends it on the plane itself, each point of the
  profile running up to where it meets the plane, so the end slants. A
  datum's plane follows the datum when it moves. A tilted plane that
  crosses the profile, part of the profile on each side, fails with "The
  plane of the end face crosses the profile. Pick a face the whole profile
  lies on one side of, or pick Distance." for a face and "The end plane
  crosses the profile. Pick a plane the whole profile lies on one side of,
  or pick Distance." for a datum, a profile touching it builds. A plane
  clear of the profile that it meets more than 1 km away along the profile
  normal fails with "The plane of the end face meets the profile more than
  1 km away. Pick a face nearer the profile, or pick Distance." and a
  datum with "The end plane meets the profile more than 1 km away. Pick a
  plane nearer the profile, or pick Distance.", a flat End face running
  along the profile normal with "The profile never meets the end face.
  Pick a face the profile meets, or pick Distance." and a datum with "The
  profile never meets the end plane. Pick a plane the profile meets, or
  pick Distance.", a face on the sketch plane with "The end face lies on
  the sketch plane. Pick a face away from it." and a datum with "The end
  plane lies on the sketch plane. Pick a plane away from it.", and a
  deleted datum with "The end plane is no longer in the model. Pick
  another face or plane.", all with Pick again on End face. A suppressed
  datum fails it naming the datum, like every step reading a suppressed
  one. Hiding the datum changes nothing. A To face step saved before this
  ends flat at the depth its End face's plane has along the profile normal
  through the sketch origin, as it did, without the crossing and 1 km
  failures above, until another End face is picked, or another extent and
  then To face again. Clicking the End face it holds or accepting it
  unchanged keeps the flat end, and the dialog shows no sign of it.
  Clearing the End face picks All, so a face picked after that, the same
  one too, ends on its plane. An End face or a picked face an earlier step
  split into pieces is described in `naming.md` section 13. To next ends
  each part of the profile where it first meets the body, on flat and curved
  faces alike, for sketch regions and picked faces. A new To next and a
  curved To face run along the profile normal when the profile meets the
  body or End face that way, and the other way only when it meets nothing
  there, so a pillar sketched on a block's top runs up to a plate above
  rather than down through the block. A To next also runs the other way when
  only part of the profile meets the body along the normal and all of it
  does the other way. A curved To face that part of the profile misses fails
  with "Part of the profile misses the end face. Pick a face the whole
  profile meets, or pick Distance." and a To next that neither way takes the
  whole profile with "Part of the profile misses the body. Move the profile
  over the body, or pick Distance.", which Flip can't help.
- Accept of a new or edited To next stores the side the preview shows, once
  the build of the preview is there, which an Accept pressed before waits
  for. The step then looks there first, so a wall that grows or shrinks on
  the other side later doesn't move it. When its own wall is gone, or part
  of the profile no longer meets it while all of it meets the body the other
  way, the step runs the other way and warns, "The profile meets no body on
  the side this was made for, so it now cuts on the other side." or "Part of
  the profile misses the body on the side this was made for, so it now cuts
  on the other side." ("runs to" for Add and New body). Looks right or
  Accept stores the new side. Several faces that run different ways store no
  side, and their warning has no Looks right.
- A To next saved before this keeps the rule of a new one on every build, so
  a wall that grows into the way along the normal still takes it, without a
  warning. It stores its side once its dialog is accepted, also unchanged.
- A new step that runs along the normal is stored like those older ones.
  It stays on its wall while that is there, and turns without a warning
  when the wall is gone.
- A Subtract To next whose profile starts outside the body, beside it or
  in one of its cavities, cuts through the first stretch of material it
  meets and ends where the profile leaves the body again, on flat and
  curved faces alike. A pocket through one wall of a hollow part leaves the
  opposite wall whole, and a cut from outside a solid cylinder goes through
  all of it. A profile that starts in the body, like one sketched on a face
  to cut into it, still ends where it first meets a face, and Add and New
  body end where the profile first meets the body.
- An extrude that changes nothing says so in its dialog: "This cut removes
  nothing." and "This adds nothing.", for Distance followed by a pointer to
  Flip once a mode is picked, for a cut only when it removes something the
  other way. While the depth's sign sets the mode, an add points to Subtract
  and a Distance cut to Add. A To next that adds nothing points to Flip when
  it adds something the other way.
- A cut that would remove the whole body fails with "This cut would remove
  the whole body. Make it smaller, or delete the body instead." and the
  body stays.
- An added Extrude, Revolve, Sweep or Loft fuses only with the bodies it
  touches, and one that touches no body builds a separate part and stays
  an Add. Its dialog says so in an info line, "Doesn't touch the body, so
  this becomes a separate part.", and so does the dialog of a first one
  whose pieces don't touch (a picked island in a hole, "This makes 2
  separate parts, since its pieces don't touch."). Neither marks the
  step's Design row. The line shows whenever the step builds that way,
  also when the accepted step opens again, and leaves once the profile
  touches the body or another Operation is picked. New body builds the
  same parts without it.
- An Add that leaves a hollow without an opening, like a cover extruded on the
  rim of a box, says so in an info line: "This closes the hollow inside the
  part for good. For a lid that comes off, pick New body or use the Lid
  tool." A cover that leaves an opening says nothing.

- Picking a planar face of a body extrudes that face (press-pull).
- Sketch dropdown buttons (`Sketch 1` pills) go away: the sketch is implied by
  the picked regions.
- Selection fields replace every "Use picked face", "Use selected faces" and
  `pick_edges`/`done` banner: Fillet and Chamfer use an `Edges` field, Shell an
  `Leave open` field, all with the same rules.
- In sketch mode, model faces and edges are pickable for Project and as
  dimension references, shown with the same hover tint.
- A model edge projects as the line, circle, arc, ellipse or elliptical arc
  its projection onto the sketch plane is, whatever curve the kernel stores: a
  fillet's spline rim as an arc, a circle seen side on as its diameter and one
  seen at a slant as an ellipse, like Fusion. The curve
  is recognized from points sampled along the edge (`walk::sketch::recognize`).
- An edge that projects to any other curve (a spline, the rim of a hole
  through a round wall) becomes a fixed curve
  that follows the model like the rest. It is the edge's own curve in cubic
  pieces, exact for a spline and within 1e-6 mm for others
  (`walk/projected_curve.rs`). A closed one and a part of a circle or ellipse
  run counterclockwise in the sketch whichever way the model's edge runs, so
  the pieces a line cuts them into keep their names when the plane faces the
  other way. Where it runs back along itself, as that rim
  does seen from the side, it is drawn once and is open there. It bounds
  regions, carries a Sweep path, cuts in Trim and is copied by Mirror, Offset
  and the patterns, and its ends take what a projected line's ends take.
  Tangent takes it and points can be held on it. Only a dimension of its size
  is refused: "A projected curve has no single size. Dimension its ends."
  Drawing doesn't snap to such an edge before it is projected.
- Drawing and point drags snap onto model vertices and edges as projected
  onto the sketch plane (Fusion's auto project on reference). A click or
  release that commits Coincident onto a model vertex or Point on curve
  onto a model edge projects just that vertex or edge with it, as one undo
  step, linked to the model like a Project tool projection. A straight
  model edge also snaps at its midpoint (Midpoint onto the projected edge),
  like Fusion. Model snaps rank after the sketch's own points, midpoints and
  curves, in the same zones, the midpoints right after the vertices, and
  where projections overlap the one nearest the plane wins. Projections
  meeting at a model vertex share one point, so a Coincident on a corner
  holds both edges' ends, unless a constraint or pattern already holds an
  edge's own end there. Deleting that point deletes only the projection it
  came with (`delete_changes`).
- A projection whose model edge or vertex an earlier step no longer makes
  draws nothing. The sketch dialog's status block names how many are lost,
  and its Delete removes them with their constraints as one undo step.
  Projections lost because their step is suppressed show one line naming
  that step, without Delete, since unsuppressing brings them back.
- Dimension and the Constrain tools pick model vertices and edges the same
  way, like Fusion: after the sketch's own points, curves and origin and
  before its axes, only what the armed constraint can take, and while a
  dimension waits for its placement only as close as an axis. The added
  constraint projects just the picked vertex or edge with it as one undo
  step, and a pick dropped before that projects nothing.
- With Select, dragging a line's body moves the line and dragging a circle's
  or arc's rim changes its radius around its center, through the sketch's
  constraints like a point drag (`drag-constrain.md` section 1). A press
  without travel still selects the curve.

## 8. Drawing tool variants

Rect, Circle and Arc each draw one of several variants, Fusion 360's set,
and the Draw group has Slot and Polygon after Spline:

| Button | Variants, the first one the default |
|---|---|
| Rect (R) | 2-point rectangle, Center rectangle, 3-point rectangle |
| Circle (C) | Center circle, 2-point circle, 3-point circle, Ellipse, Elliptical arc |
| Arc (A) | 3-point arc, Center arc, Tangent arc |
| Slot | Center-to-center slot (no key) |
| Polygon | Inscribed polygon, Circumscribed polygon (no key, after Slot) |

Dropdown: a button with variants is a split button (`crates/part-workspace/src/draw_tools.rs`,
the variants drawn in `sketch_mode/variants.rs`), the tool on the left
and a narrow `▾` on the right. The `▾` opens a menu of the variants, each
with its icon, the current one checked. Picking one arms it and makes it
the button's variant: the button shows its icon and its tip names it
("Center rectangle (R)"). A press on the button, or its key, arms that
variant. The choice is remembered per user in the library state, like
`Show all constraints`, so it survives a relaunch and holds in every
document. A tool that left a narrow toolbar opens its variants as a submenu
of its group's menu, and under touch density the variants of every tool are
in that menu, as the `▾` is too narrow for a finger (`ux-core.md` 5.3). A
Phone's tool strip has no `▾` either, its `More` opens the tool gallery. The
gallery (`All tools`)
shows a tile per variant in place of the button, whose label wraps onto
the line a greyed tile keeps for its reason.

Every click places its point the way the plain tools do: it snaps and
infers what the plain tools infer, and the preview shows the whole shape
under the cursor once the last click would complete it. Each variant draws
one shape and hands back to Select, and a drag from the press to the
release is its first two clicks. The constraints a variant adds are the
shape's own (user constraints), like a plain Rectangle's sides, inferred
ones stay automatic.

- 2-point rectangle: opposite corners, as before. Horizontal and Vertical
  on its sides.
- Center rectangle: the center, then a corner. Horizontal and Vertical on
  its sides, two construction diagonals, and the center point is the
  Midpoint of the first diagonal, so it stays the center when a corner is
  dragged or a side is dimensioned.
- 3-point rectangle: the two ends of one side (that side infers Horizontal,
  Vertical, Parallel or Perpendicular like a line), then a third click whose
  distance from that side sets the depth, on the side the cursor is. The
  side is Perpendicular to the next one and both are Parallel to their
  opposite sides, so the rectangle keeps any angle. The third click only
  sets the depth, it never snaps.
- A click of any drawing tool that would give its shape no size draws
  nothing and keeps the clicks before it, like a Line end on its start, so
  the next click finishes the shape: a rectangle corner snapped onto the
  vertical or horizontal through the first corner or the center, a zero
  depth, a circle, polygon or arc rim on its center, or a 3-point arc whose
  third point lies in line with its ends.
- Center circle: the center, then a point on the rim, as before.
- 2-point circle: the two ends of a diameter.
- 3-point circle: three points on the rim.
  The clicks of both are positions on the rim: a click on a stored point
  or the origin puts that point on the circle (Point on curve). Neither
  adds points of its own, only the circle and its center. The last click
  on a line, circle or arc where the circle touches it adds Tangent with
  it, like the Center circle's rim click and the 3-point arc's third
  click (`drag-constrain.md` section 1).
- Ellipse and Elliptical arc: the center, the end of an axis, how wide, and
  for the arc its start and end (`sketch-ellipses.md`).
- 3-point arc: start, end, then a point on the arc, as before. A start or
  end on another arc's end, leaving along that arc, adds Tangent with it,
  as does a center arc's start.
- Center arc: the center, then the start (setting the radius), then the
  end, which only sets the angle and lands on the circle. The arc runs the
  way the cursor turned around the center after the start click,
  counterclockwise when it has not moved. Taps alone give no turn, so a
  tapped end takes the shorter way. Holding the finger and moving it
  around before lifting turns it the long way.
- Tangent arc: the first click must land on the end of a line or arc (where
  several end, the last drawn one), else it does nothing. Projected curves
  and the origin don't count, and with snapping off it never starts. The arc starts there along that curve's
  direction and the second click sets its end. It adds Tangent with that
  curve, touching from inside when the old arc's center lies on the same
  side as the new one's. A second click straight ahead draws nothing.
- Slot (center to center): the first center, then the second (a
  construction line joins them and infers Horizontal or Vertical like a
  line), then a third click whose distance from that line sets the width,
  never snapping. Two lines and two arcs, each line Tangent to both arcs,
  and Equal radius on the arcs.
- Inscribed and circumscribed polygon: the center, then a corner or the
  middle of a side. The sketch stores an editable polygon that owns its
  lines (`sketch-polygons.md`).

Debug driver: `msg tool:<rect|rect-center|rect-3pt|circle|circle-2pt|circle-3pt|ellipse|ellipse-arc|arc|arc-center|arc-tangent|spline|text|slot|polygon|polygon-out>`
arms a variant and remembers it like the menu, `msg toolmenu:<label>` opens
the `▾` menu of the toolbar button with that label (`rect`, `circle`,
`arc`, `polygon`).

## 9. Live size while drawing

The line, the 2-point rectangle, the center rectangle, the center circle,
the ellipse, the elliptical arc and both polygons show their size while the
shape follows the cursor
(`ToolState::sizes`), and take a typed size, like Fusion 360. Other tools
show no size yet, and the line shows no angle yet.

- Values: a line shows its length, a rectangle its width and height, a circle its diameter,
  an ellipse its length and width, an elliptical arc both radii (`sketch-ellipses.md`),
  a polygon its circle's diameter and its side count (`Sides 6`, below the
  center, without a unit or ruler, `sketch-polygons.md`), as grey rulers with value pills placed like a new dimension's (section
  4), clear of each other and of the panels where a side allows. A
  rectangle measures on the sides away from the cursor, so moving toward
  a pill never pushes it away. Each length's pill takes the first spot
  along and across its side clear of the other pill, the panels, the
  suggestion bar and the view's edge, inside the shape only when every
  distance outside it is covered (`dimension_layout::ruler_spots`, sized
  for touch density). While both sides of a
  rectangle are shorter on screen than a pill
  (`dimension_layout::joined`), one joined pill "3 x 2 mm" shows both
  sizes diagonally beside the first point, away from the cursor and clear
  of the panels and the dimension values, else at the diagonal under the
  fewest of them (`dimension_layout::joined_spot`), each number typed into on its
  own, and the rulers hide. A pill never wraps its text, one reaching
  past the right edge sits against it. A circle's diameter sits outside its rim
  on the side away from the cursor and keeps that side once the radius
  reaches 10 px, for the same reason (`ToolState::size_side`). It takes another side only while a
  panel covers it. While a finger draws, it sits above the shape instead,
  a polygon's side count on top of it, so both stay above the finger
  (`sizes::hold_side_up`). Values the suggestion bar would cover move up
  together onto it, and both stay below the header. On a phone held sideways
  with less room between the two than both need, the side count sits beside the
  diameter on the bar (`ValueRoom::stack`). Right after the first click, before the
  cursor moves, they read 0 x 0 beside that point.
- In a chain the pill also takes typing right after a click, on the chain's
  check dot (section 8), which hides the length only while nothing is typed
  into it.
- The length of a chain's next line stays at least 16 px off that line, clear
  of the points that close the chain and of the check dot, and first of all
  on the side away from the lines before it (`dimension_layout::chain_spot`,
  as wide as its field while it is typed into). It changes sides only once the
  line has turned 12 px past the middle of those lines
  (`ToolState::line_side`), so it never jumps while the pointer rests. While
  the mouse rests on the last point a typed length shows below it, or above
  when it would lie on a point that closes the chain, and the mouse passes
  through it.
- A finger's tap leaves no cursor to follow, so the next corner may land
  anywhere around the first point. Until a finger draws the shape, the sizes
  sit with their names in a row (`Length 0 mm`, `Width 0 mm` `Height 0 mm`)
  and a tap on one types into it. The row stays until the shape is placed or
  canceled, also while the last size is typed, so a tap on the next size
  never draws a corner, and a tap beside the row still does.
- The row sits on the left end of the suggestion bar, on its right end while
  the first point lies within 100 px of the left one, and on Phone at the
  left under the sketch's chip while the point is close to both or level
  with them, as where the system keyboard leaves a low view. Under the chip
  it goes below the chip's note, its open popover or the card of a lesson,
  and a popover that leaves no room hides it until it closes. The first point and the window
  choose the place (`PartWorkspace::parked_row`), so typing never moves it.
  It moves only when the window or what shows under the chip changes, as
  when the keyboard opens or closes, and never while a finger is down.
- Typing (`crates/part-workspace/src/draw_size.rs`): a digit, `.` or `-` that no field takes
  types into the first value (length, width, diameter), which is outlined in
  `ACCENT` while it takes typing. Tab keeps what was typed and moves typing to the next value
  (height, then back to width), also for a digit typed right with it,
  Shift+Tab to the one before, staying on the
  first. A click or tap on a pill types into it,
  with the on-screen keyboard on touch (`icara::system_keyboard`). The
  field keeps its text, its caret and that keyboard when the joined pill
  splits, the pills join again or Enter moves typing to the next size
  (`draw_size_overlay` draws it on a layer of its own). A tap on a field
  that lost the focus selects its text, as in a dialog, so a new number
  replaces the old one. The shape holds still while the mouse is over a
  pill or a panel (`pointer_free`), except where a chain closes (section 2).
  A value reads units and parameters
  like a dimension's field. A formula like `0+thick` stays the formula of the
  dimension it makes, in the same undo step, as when typed into the
  dimension later.
- While these values show, `(`, `=` and a letter that begins the name of a
  parameter of the document type into the outlined one too, upper or lower
  case, so `thick` never arms Circle. A letter no name begins with stays the
  shortcut of its tool, and before the first point every letter does. Once a
  value is being typed every key goes on in it. Tab first completes a name
  begun with, like in the other number fields, while the text isn't a value
  yet.
- A typed value holds that size on the side of the first point the cursor
  is on, and the cursor sets the rest. Only a click on a point that closes the
  chain goes before a typed length (section 2), while Enter places the line with
  its length, also with the pointer there. A typed length that reaches such a
  point (within 1e-6 mm, the line pointing within 10 px of it) joins it and
  ends the chain, with Enter or a click. The length then becomes a dimension
  only when the closed loop doesn't give it already, so a square typed all
  around keeps three and has no conflict. While a size is held the second
  click snaps nothing but a line's direction (`ToolState::typed`): a
  line with a typed length still snaps Horizontal, Vertical (as far off as
  any drawn line, section 2), parallel or perpendicular and keeps that constraint, the cursor choosing the
  direction and the typed value the length. A polygon's side count
  holds no size, so a typed Sides pill leaves the second click snapping. The camera stays still while the shape follows the
  cursor, and the value being typed stays inside the view.
- Enter or a click places the shape. Each typed value becomes a driving
  dimension in the same undo step: the line's length between its ends
  (its chain goes on with the next length live), the width on a horizontal side, the
  height on a vertical one, the circle's diameter, the polygon circle's
  diameter (its side count only sets the count). Untyped sizes stay
  free. While the pointer still rests where it placed the last point, as after a
  finger's tap or after Enter, a typed length has no direction yet: the bar's
  prompt reads `Click where the line goes`, Enter keeps the length, and the next
  click or tap gives the direction, also where the pointer rests once that is off
  the line's start. A rectangle or
  ellipse goes right and up from there. When the placed shape reaches outside the free part of the
  view, the view zooms out until it fits, its first point held still on
  screen (unless it lies near the edge), like after a typed dimension
  (section 4). While a size reads 0 a click places nothing and Enter moves typing
  to that size. Text a value does not take holds it at 0, and shows its
  hint on Enter or a click and places nothing.
- Esc puts the value being typed back to live, else every held size, and
  with none held ends the tool as before. Enter with no size held stays
  in the sketch, and a digit while no shape follows the cursor still says
  what to do.

Debug driver: `msg drawsize:<n>` types into value `n` (0 for the length, width or
diameter, 1 for the height or a polygon's sides) like a click on its pill.

## 10. Points

`Point` (N) comes after Polygon in the Draw group, before Text, with a dot
in a crosshair as its glyph. It places lone points: sketch points no curve
uses, for dimensions and constraints to refer to and for holes to drill at,
like Fusion's Point.

- Each click places one point, and Point stays armed for the next like a
  running Line chain, until Esc, Done, Select or another tool. A drag
  places the point where it is released, so a finger sees the snap above
  it (`ux-core.md`).
- A click snaps and infers like the first click of the other drawing tools,
  with a dot where it lands and the glyphs of what it adds beside the
  cursor: Coincident on the
  origin or a projected point, Midpoint on the middle of a line, Point on
  curve on a curve, and on model vertices, edges and edge middles with
  their projection (section 7). A click on a point the sketch can move
  already adds nothing. With snapping off a point lands at the cursor.
- The suggestion bar reads `Point` and "Click to place a point", its Done
  ends the tool. Each point is one undo step.
- A lone point draws as a dot like every sketch point, in the colors of
  section 5: `ACCENT` while it can still move, `INK` once defined and
  `DANGER` while a conflicting constraint holds it. Outside sketch mode the
  lone points of a shown sketch draw as dots in the color of idle sketch
  curves, since no curve shows them.
- A point that a Midpoint holds on a construction line counts as used by
  that line, so it is not a lone point: a center rectangle's center draws
  only in sketch mode, as before the Point tool. A point placed with Point
  on the middle of a construction line behaves the same. Once that line is
  deleted the point is lone again.
- It picks, drags, dimensions, constrains and deletes like any point, and
  takes two degrees of freedom. A sketch holding only points reads its
  degrees of freedom, not "Nothing drawn yet".
- A Hole picks it as a center like the end of a line (`hole.md`).
- It never bounds, splits or joins a region and never changes a region's
  key, also where it lies inside a region, on a curve or where curves
  cross.
- Patterns, Mirror and Offset copy curves, so a selected lone point stays
  out of them. Trim and Extend act on curves, a fillet or chamfer takes a
  corner of two curves, and Construction (X) marks curves, so none of them
  takes a lone point.
- A lone point is stored like every sketch point (`Sketch::points`), so
  the saved project, the recovery file of an open sketch and the `.hinagata`
  export hold it with no new data. Exports to STEP, STL, 3MF and OBJ write
  bodies, and DXF the curves of a sketch, never its points.
- A Loft starts or ends at the Point of a sketch that holds nothing else to
  loft (`sweep-loft.md`).

Debug driver: `msg tool:point` arms Point.

## icara mapping

Existing: `panel` (Sketch, Extrude), `captioned_group` + `labeled_button`
(Draw, Modify, Constrain, `active` for the armed tool), `segment_button`
(Extent, Operation), `glyph_button` (constraint glyphs), `pill_button`,
`shield`, theme colors.

NEW:
- `dialog_footer`: full-width split `Cancel` | `Accept` bar as in extrude.png,
  Accept can be disabled.
- `value_field`: label, text input, unit suffix, validation outline and hint.
- `selection_field`: label, chip with count or name, clear `✕`, active outline;
  clicking makes it the pick target.
- `prompt_line`: one-line instruction above the footer of the dialog, can blink.
- `checkbox` styled for the paper theme (`Show all constraints`).
- Viewport side (not icara, `modeling-workspace` render nodes): origin plane
  quads, ruler/dimension annotations, glyph plates anchored to geometry, hover
  tints, pick index badges.

## Phasing

Phase 1:
- Pick-to-choose plane with origin planes, faces and datums, preselection,
  labeled Offset field, Sketch dialog with footer, toolbar regrouping and
  renames.
- Constraint state machine rules 1 to 17 for all existing constraint types.
- Ruler for line length, circle diameter, arc radius, point-point distance,
  converting to a dimension, Dimension tool with placement.
- Glyph visibility on hover/selection, Show all toggle, glyph hover highlight,
  select and delete.
- `value_field` everywhere with mm and degrees.
- Face and region picking in model mode, Extrude with a `Profiles` field and no
  all-regions default.

Phase 2: point-line and line-line distances and angles in the ruler, auto
constraints review, geometry-first multi-entity Horizontal/Equal, unit
switching per document, expressions and named parameters, driven (reference)
dimensions in parentheses (SolidWorks), a context mini toolbar of valid
constraints next to the selection.

Out of scope: 3D sketches.

## Acceptance criteria

Plane picking is tested through the viewport (`move`/`press`/`release`), not a
new `msg`. `dump` must additionally log the armed constraint, pick list,
selection and DOF count.

1. `msg add:sketch`, `shot`: three translucent origin planes visible, the
   dialog shows "Pick a plane or a flat face in the view." and the XY, XZ and
   YZ buttons under Plane, Finish greyed.
2. Hover the XZ plane center, `shot`: only that plane is highlighted. `press`,
   `release`: camera faces XZ, dialog shows `Plane [ XZ plane ]` and the
   header shows Draw, Modify, Pattern, Constrain groups and no "Finish
   sketch" text.
3. Esc right after `msg add:sketch`: the timeline has no new row and
   `msg undo` does not change the step count.
4. Draw a rectangle, `dump` shows nothing armed. Header Perpendicular button
   is enabled in the screenshot with an empty selection.
5. Constraint first: click Perpendicular, click line 1, click empty canvas,
   click line 2: `dump` shows one new Perpendicular constraint and nothing
   armed.
6. Geometry first: select line 1 and line 2, click Perpendicular: identical
   `dump` result as test 5 on a fresh sketch.
7. Select one line, click Perpendicular: `dump` shows Perpendicular armed with
   P = [line 1]. Press Esc: P empty, still armed. Esc again: nothing armed.
8. Symmetric with picks line, point, point in that order equals points first,
   line last (compare `dump`).
9. Select one line, `shot`: a grey ruler with a length in mm is next to it.
   Press D, type `25`, Enter: the line length is 25 mm (`dump`), the dimension
   shows "25 mm" in `INK`.
10. With no selection or hover, `shot` shows no H/V/⊥ glyphs. Hover a
    constrained line: its glyphs appear. Check `Show all constraints`: all
    glyphs appear.
11. Click a Perpendicular glyph, press Delete: the constraint count drops by
    one, geometry count unchanged.
12. Every numeric field in Sketch, Extrude, Hole, Shell, Revolve and Pattern
    dialogs shows a label to its left and a unit in the field after commit
    (visual check on `shot`).
13. Model mode: `msg add:extrude` with nothing selected, `shot`: no preview,
    Accept greyed, `Profiles` field outlined. Click one region: preview of that
    region only.

## Decisions

Every recommendation below was accepted.

1. Sketch dialog footer: `Accept` or `Finish`? Recommendation: `Accept`, the
   same words as every feature dialog, since the sketch is a draft like any
   other feature. Changed later for the sketch only: a sketch reads
   `Finish` (the suggestion bar's tile, the phone's bottom row and the sketch
   dialog's footer), every other dialog keeps `Cancel` and `Accept`.
2. Undo inside an open sketch draft: step back one sketch edit, or cancel the
   whole draft? Recommendation: Ctrl/Cmd+Z undoes the last edit inside the
   draft (Fusion, Onshape), the draft still becomes one entry on Accept.
3. Sticky constraint tools for repeated use? Recommendation: not sticky by
   default. Later, double-clicking a Constrain button locks it (Fusion
   convention for repeated sketch tools).
4. Allow `Extrude` from sketch mode (finish and extrude in one step, as Fusion
   does)? Recommendation: phase 2, as `Accept and extrude` in the dialog, to
   keep "Create tools disabled while a draft is open" intact. Built as
   `Finish and extrude` in the suggestion bar (`ux-core.md` section 3.2).
5. Glyphs default hidden conflicts with Fusion, where they show by default.
   Recommendation: hover-driven, the toggle serves Fusion
   users.

### Locking a tool

Builds the "later" of decision 3, rule 9 stays.

- Tools act once as today: a drawing tool draws one shape, a Constrain tool applies once, Line draws one chain, and Dimension armed without a selection stays armed.
- A double click or double tap on a tool's button, a second press within 300 ms (`gesture::DOUBLE_TAP`), locks the tool (`PartWorkspace::press_tool`). Its button draws armed with a lock mark, and a tool that acts once (a drawing tool, Line, a Constrain tool) stays armed after each shape, chain or constraint until Done, Esc, Select or another tool.

Not chosen: every tool stays armed until Done, Esc or Select.
