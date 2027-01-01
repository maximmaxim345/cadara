# Sweep and loft options

Scope: the options Fusion's Sweep and Loft have beyond a plain sweep and
loft: a round profile without a sketch, twist, taper and orientation of a
sweep, a sweep along part of its path or along a path with a guide rail,
a loft along a centerline, a loft to a point and a closed loft. What the user does and sees,
what is stored, and what is left for later.

Builds on: the Sweep and Loft steps, the Sweep path and its `Chain
selection` checkbox (sweep-path.md), step numbers with expressions and the
draft preview in green and red.

## Sweep

### What the user does and sees

The Sweep dialog starts with Profile, `Sketch` or `Round` (segment buttons,
`Sketch` for a new sweep). With `Sketch` it then reads, top to bottom, like
Fusion's:

1. Profiles and Path.
2. Extent: `Whole path`, `Distance` or `Percent`, with the number below it and
   `Flip` beside the number (Extent below).
3. Operation.

The line `More options` under them (`steps.md`) holds the rest:

4. Type: `Path` or `Path + guide rail` (segment buttons, `Path` for a new
   sweep).
5. With `Path + guide rail`: a Guide rail field. It picks sketch curves like
   Path does and follows the same `Chain selection` checkbox: checked, a
   click picks a tangent chain, unchecked, single curves. The walk joins the
   rail's curves end to end like the path's. The rail may lie in the path's
   sketch or in another one.
6. With `Path + guide rail`: Profile scaling, `None` (the rail only turns
   the profile about the path) or `Scale` (the profile also grows or shrinks
   so it keeps touching the rail). The profile keeps the size it was drawn
   with where it lies, whichever way the path and the rail were drawn.
7. With `Path`: Orientation, `Perpendicular` (the profile turns with the
   path, as every sweep did so far) or `Parallel` (the profile keeps the
   orientation it was drawn in and only moves along the path, like
   Fusion's Parallel).
8. With `Path`: Taper angle and, while Perpendicular, Twist angle, both
   numbers in degrees with labels and units, typed like any step number
   (expressions and parameters included). The first number in sight takes
   typing.
9. `Chain selection`, for the path and the rail.

- Twist turns the profile about the path from its start to the path's far
  end by the angle, counter-clockwise when looking back along the path at
  the profile (right hand rule about the direction leading away from the
  profile). Accepted from -36000 to 36000 degrees (100 turns), also past
  360 degrees, negative turns the other way.
- Taper grows the profile (positive) or shrinks it (negative) along the
  path, about the point where the path meets the profile's plane, so the
  profile's point farthest from the path runs out at the taper angle: a
  circle centered on a straight path sweeps a cone frustum with exactly that
  half angle. Accepted from -89 to 89 degrees.
- Twist and taper combine. Both measure from the end of the path nearest the
  profile, so a profile drawn at the path's end twists and tapers toward its
  start.
- The draft previews every option in green and red like other sweeps.
- Failures show in the dialog's status block like other sweep errors:
  "The taper shrinks the profile to nothing before the path ends. Use a
  smaller taper angle.", "The sweep could not follow the guide rail. Pick a
  rail that runs beside the path along its whole length." (a rail the kernel
  cannot pair with the path), and the existing "could not build" line
  otherwise. A deleted rail says "The sketch or a curve of the guide rail
  was deleted. Pick the guide rail again.", rail curves that don't join say
  "The guide rail curves don't join end to end. Pick curves that form one
  chain.", both with Pick again on the Guide rail field. A rail whose sketch
  fails stops the sweep like a failing path sketch.
- A closed path (a circle, or curves that end where they start) takes no
  Twist or Taper, unless its Extent covers only part of it: the dialog says
  "Twist and taper need a path with two ends. Pick an open path, or set both
  to 0." with Pick again on the Path field. Orientation and a guide rail work on closed paths.
- A sweep with all options at their defaults (Path, Perpendicular, no
  twist, no taper) builds exactly as before, with the same face names.

### Extent

The sweep runs along the whole path, or along part of it from its start:

- `Distance` takes a length along the path in the document's unit, `Percent`
  a percentage of the path's length, above 0 and up to 100. Both are step
  numbers with expressions. A distance stays as typed when the path gets
  longer, a percentage grows with it.
- The start of the path is its end nearest the profile. For a round profile
  it is the end the rod starts at. `Flip` measures from the other end.
- That end is saved with the part. A Fillet before the sweep on a corner the
  path ends at, or a curve added at the far end, leaves a round sweep where
  it is. Only when the path no longer ends there is the start chosen anew.
  With a drawn profile the saved end counts where both ends of the path are
  equally near to it.
- On a closed path the sweep starts where the path crosses the profile's
  plane, the crossing nearest the profile, also in the middle of a curve,
  and a round one at the start of one of its curves. A path in one sketch
  runs counterclockwise as its sketch is seen, whatever way its plane is
  tilted. A path through several sketches or along edges runs
  counterclockwise as seen from above, from the front when upright and from
  the right when across the front. `Flip` runs the other way.
- Choosing `Distance` starts at a round length up to half the path,
  `Percent` at 50 %. Switching
  between the two keeps the end of the sweep, and `Whole path` and back
  brings back what was typed.
- While the number takes typing a knob with an arrow sits on the path where
  the sweep ends. Dragging it follows the path around its bends, snaps to
  round lengths or whole percent, and stops at the path's end. Where the
  path crosses or closes on itself in the view, the knob stays on the part
  it is on.
- Twist spreads over the part, so it is reached where the sweep ends. Taper
  and a guide rail act along the part as they do along the whole path.
- A distance past the path's end sweeps the whole path and warns on the
  step: "The path ends after 101 mm, so the sweep does too. Enter a smaller
  distance, or sweep along the whole path."
  A percentage above 100 warns "The path ends after 100 %, so the sweep does
  too. Enter a smaller percentage, or sweep along the whole path."
- An expression that comes to 0 says "The sweep needs a distance above 0.
  Enter a larger one, or sweep along the whole path.", for a percentage "The
  sweep needs a percentage above 0. Enter a larger one, or sweep along the
  whole path."
- The part has to reach the place nearest the profile where the path meets
  the profile's plane, else "The sweep ends before the path reaches the
  profile. Sweep a larger part of it, flip it, or draw the profile at the
  start of the path." So a profile in the middle of the path needs a part
  long enough, and `Flip` on a U with both ends in the profile's plane is
  refused until the part comes round to the profile.
- With a part, the end at the profile is the one named the start, also where
  the far end comes back into the profile's plane, as at half a circle.
- The faces swept along each curve keep their names whatever the part, so a
  Fillet on one of them holds while the sweep still reaches it.

### Round profile

`Round` sweeps a rod or a tube along the path without a sketch or a plane
for its section, like Fusion's Pipe. The dialog then reads:

1. Diameter, a tenth of the body's shortest side for a new one, or 10 mm
   without a body.
2. `Hollow`, a checkbox. Checked, the rod is a tube and Thickness below it
   sets its wall, inward from the diameter. It starts at 1 mm, or at a
   quarter of the diameter when that is less.
3. Path and `Chain selection` (sweep-path.md), Extent as above, and
   Operation.

- The circle sits across the start of the path with its center on it, so
  the path runs through the middle of the rod.
- Type, Profiles, Orientation, Taper and Twist hide. What they hold is kept,
  and switching back to `Sketch` shows it again. Switching to `Round` again,
  or Hollow off and on, brings back the sizes typed before.
- Switching starts picking the first field that is still empty, so `Round`
  on a new sweep picks its Path at once. A short sheet on a phone opens
  down to the Path field.
- Diameter and Thickness are step numbers with expressions. The view shows a
  drag handle for each at the start of the path.
- The rod starts at the same end whatever curve was clicked first, so a
  Fillet on one end stays there when the path is picked again: at the end
  whose sketch curve has the smaller id, else at the edge of the body whose
  name sorts first. An edge alone starts at the corner whose faces sort first.
- The tool search finds it as `Pipe or tube`, which opens Sweep on `Round`
  (ux-core.md).
- A bend narrower than the rod says "The sweep intersects itself. Bend the
  path less tightly than the profile's size, or keep its turns apart." A wall
  of half the diameter or more says "The wall leaves no room inside the
  tube. Enter a wall below half the diameter, or uncheck Hollow for a full
  rod." An expression that comes to 0 says which size needs to be larger.
- At a corner of the path the rod gets a mitre (sweep-path.md).
- A path that closes without lying in one plane builds with a round
  profile, unlike with a drawn one (sweep-path.md).

### Choices made like Fusion

- Twist and Taper are typed numbers without drag handles. Fusion shows
  none for them either, and an angle handle along a curved path has no
  natural place.
- Twist only with Perpendicular: Fusion's Parallel keeps the profile still,
  so a twist about a fixed direction has no meaning there. The Twist field
  hides while Parallel is chosen and its value is kept for switching back.
- A guide rail sweep has no Orientation, Twist or Taper (the rail decides the
  orientation and the scaling), like Fusion's Path + Guide Rail type.
- Fusion's Distance is a share from 0 to 1, and one more on the other side
  for a profile in the middle of the path. Here a length can be typed as
  well, and the sweep always measures from an end of the path.
- Fusion's Profile scaling has a third choice, Stretch (scale across the
  rail only). Left for later, see below.

### What is stored

`Sweep` gains:

- `orientation: SweepOrientation` (`Perpendicular` or `Parallel`),
- `twist: f64` and `taper: f64`, radians,
- `guide: Option<SweepGuide>`, where `SweepGuide { rail: CurveChain, scale:
  bool, scales_from_profile: bool }` and `CurveChain { sketch: Uuid, curves:
  Vec<Uuid> }` (the sketch and its entities, end to end, empty until picked).
  `None` is the Path type. `scales_from_profile` is set for every new guide
  rail and missing in sweeps saved before it (`saved-format.md` section 11),
- `round: Option<RoundProfile>`, where `RoundProfile { diameter: f64, wall:
  Option<f64> }`. `None` is a profile from a sketch. With it the sweep reads
  neither `profile_sketch` and `regions` nor the three fields above, and does
  not depend on their sketches,
- `part: Option<SweepPart>`, where `SweepPart { length: PartLength, flipped:
  bool, start: Option<PathEnd> }` and `PartLength` is `Distance` in
  millimeters or `PartLength::Share` in percent. `PathEnd` names the end the part runs
  from unless `flipped`, by its curve and which end of it. `None` is the
  whole path.

Two new step numbers, `Number::Twist` and `Number::Taper`, carry the typed
expressions like other step numbers. `SweepChange` gains `SetOrientation`,
`SetTwist`, `SetTaper`, `SetGuide`, `SetRound` and `SetPart`. A round
profile's sizes are `Number::Diameter` and `Number::Thickness`, the extent's
numbers `Number::Distance` and `Number::Share`.

Every new field reads as its default when missing and is left out of the
saved step while at its default, so a sweep saved before them loads, builds
and saves as before.

### How it builds

A sweep with options builds with OCCT's `BRepOffsetAPI_MakePipeShell`
(through occara's `PipeShell`) instead of `BRepOffsetAPI_MakePipe`: one pipe
per profile loop, made solid, the hole loops' pipes cut out of the outer
one. Orientation Parallel is the fixed trihedron mode. Twist is a spine
support (OCCT has no twist law): a ruled ribbon along the path whose rulings
turn about it by the twist on top of a rotation minimizing frame, and the
pipe's normal follows the ribbon (OCCT's Darboux mode). An auxiliary spine
beside the path, OCCT's other way, made false self intersections through
tight bends. Taper is a linear scaling law. A guide rail is the
auxiliary spine itself, and Scale a scaling law from the rail's distance to
the path in each plane across it, relative to that distance at the end of the
path the profile lies at (OCCT's own contact modes either keep the
width or scale from zero). Without `scales_from_profile` it is relative to the
distance at the path's first end. Side faces
keep their `SweepSide` names from the profile edge and the path curve.

A sweep along part of its path (`walk/path_part.rs`) cuts the path's edges to
length first and sweeps along what is left like along a whole path, one edge
across the seam of a circle.

A round profile (`walk/round_profile.rs`) builds as a plain sweep of a disc
or ring made at the path's start. Two fixed ids name its outer and inner
circle in place of sketch curves, and the ends are named by the outer one
alone, so a fillet at an end holds when a rod turns into a tube. Along a
closed path in no plane the circle comes back turned about the path, which
leaves the kernel's sweep open though the circle meets itself. The two
halves of the path are swept on their own there and joined.

## Loft

### What the user does and sees

- The Sections field takes one section per sketch, in the order the loft
  runs: a region, or the Point of a sketch that holds exactly one Point (the
  sketch's Point tool, `sketch.md`) and no region. The loft then runs into a
  tip at that point. While the field picks, every point it can take shows as
  a dot, and a point wins over a region behind it. A sketch with several
  Points or a region shows no such dot, and neither corners of a body nor the
  origin are taken, as the field takes no body geometry.
- A point can be the first section, the last one or both, with a region in
  between. A point further inside says "A point can only be the first or the
  last section. Move it to an end of the list, or pick the sections again." in
  the status block, with Pick again. One region with two points always lies
  between them, whatever was picked first. Clicking a picked section takes it
  out, and clicking it once more puts it last. A picked point can be clicked
  out also when its sketch holds more by now.
- A point added to a loft leaves its regions joined as they were.
- The field counts both kinds, like "1 sketch and 1 point". With less than
  two sections, or points only, the status block says "Pick at least two
  sections: a region per sketch, or a sketch's Point at either end." and
  Accept waits.
- From two sections on, a list under the field shows them in loft order, as
  "1. Sketch 1" with a Point greyed as "point" behind its name. The view shows
  the same numbers on the sections while the dialog is open.
  - The arrows of a row move it one place up or down. A row can also be
    dragged like a step in the Design tree, by finger after a long press, and
    Esc puts a dragged row back. The arrow keys select a row, and Alt+Up and
    Alt+Down move the selected one, and the list scrolls to it. A moved row
    stays selected. While a parameter or a number is being typed, or a delete
    waits for its confirm, these keys do nothing in the list.
  - A row dragged to the edge of the list scrolls it, in a sheet with all its
    inputs. An Undo or another move of the sections during the drag ends it,
    and the row stays.
  - Each move is one Undo in the dialog, and the preview follows at once. A
    move never changes which sketches the loft has. A section picked in the
    view goes to the end of the list, as before.
  - A Point can't go between two sections: the arrow is grey and its tip says
    "A point can only be the first or the last section", the line of a drag
    turns red and a drop there changes nothing and says the same. A Point's
    own arrow takes it to the other end, and its tip says so. Where a loft
    already has a Point in the middle, its arrows bring it to an end.
  - The sketch of the row under the pointer, else of the selected row, is
    highlighted in the view.
  - In the floating dialog the list scrolls on its own past five sections, at
    touch density past four, so Accept stays in the window. In a sheet it
    scrolls with the other inputs.
- A loft to a point works with every Operation, and along a centerline with
  one region. With more regions it says "A loft to a point follows a
  centerline only with one region. Leave out the centerline, or use one
  region." A centerline longer than the way to the point says "The centerline
  goes on past the point. Pick a centerline that ends at the point." The
  point itself may lie beside the end of the centerline, and up to a
  millionth of a millimeter before it, as curves of a sketch join over such a
  gap too. A point in the plane of its region says that the loft has no
  volume.
- Below Sections, a `Closed` checkbox, off for a new loft (Fusion's Closed).
  Checked, the loft runs on from the last section to the first and makes a
  ring without end faces, as smooth where it closes as at every other
  section. The sections are in their order around the ring, whichever comes
  first.
- A closed loft takes three sections or more. With fewer it builds nothing, the
  status block says "Pick at least three sections for a closed loft, a region
  per sketch in their order around the ring." and Accept waits. With a point it
  says "A loft that ends at a point can't close. Take the point out, or clear
  Closed." A ring that crosses itself, as one whose sections are out of
  order does, says "The closed loft comes out broken. Put the sections in
  their order around the ring, or use sections that are more alike." Sections
  that all lie on one plane say that the loft has no volume. When the kernel
  can't tell whether the ring crosses itself, it is refused too, with "Whether
  the closed loft crosses itself could not be told. Move a section a little,
  or use sections that are more alike."
- With a centerline a closed loft needs a closed one, else it says "A closed
  loft needs a closed centerline. Pick one, leave it out, or clear Closed."
  Along a closed centerline a loft closes on its own, so there the checkbox
  changes nothing.
- A closed loft passes through its sections and is free between them. Three
  circles make a rounded triangle, not a round ring. A torus needs a circle
  as its centerline, or many sections: 12 are 0.02 % off its volume.
- Below it, an optional Centerline field: a click on a sketch curve
  picks its tangent chain, like Sweep's Path. Empty, the loft builds as
  before. With a centerline the transitions between the sections follow it
  (Fusion's Centerline guide type) while the sections stay where they are
  drawn. The sections may be picked in either direction along the
  centerline.
- A dialog opening on an existing loft picks into Sections, not into the
  empty Centerline field: an optional field never takes the opening pick.
- A section whose sketch lost its closed shape says "A sketch of this loft
  has no closed region. Draw a closed shape in it.", one whose sketch has
  several regions "Each section must be one region of its own sketch. Pick
  one region per sketch."
- The Centerline field always picks tangent chains, since the Loft dialog
  has no `Chain selection` checkbox.
- A centerline the kernel can't follow says "The sections can't be lofted
  along the centerline. Pick a centerline that runs through the sections."
  in the status block. A deleted one ("The sketch or a curve of the
  centerline was deleted. Pick the centerline again.") and one whose curves
  don't join name the Centerline field with Pick again.
- Along a closed centerline the loft closes into a ring on its own, from the
  last section back to the first. The kernel breaks some rings of six and
  more sections, depending on where their outlines start. The step then
  fails with "The loft comes out broken around this closed centerline. Use
  fewer sections, or pick an open centerline."

- `Start` and `End` say how the loft runs at its first and last section,
  `Free` (as the sections alone lead it) or `Tangent`: it goes on from the
  faces of the body beside the section without a crease. Every edge of the
  section has to lie on such a face, so it is drawn along the edges of the
  face it starts from. A `Weight` beside it from 0.01 to 20 times, 1 at first,
  says how far the loft keeps to that direction. It stands in the row of its
  end, so choosing `Tangent` moves no other row. Both rows hide while
  the loft is closed or has a centerline, which take no such ends, and come
  back with what they were set to.
- Of the faces at an edge the loft takes the one that ends at the section, as
  a block's side does under its top, never one that lies flat against the
  section. Where two are left it takes the steeper one and the dialog says
  "Two faces meet the first section along an edge. The loft goes on from the
  steeper one."
- "The first section has an edge without a face beside it. Draw the section
  along the edges of a face, or set Start to Free." and "A face beside the
  first section lies flat against it, so the loft can't go on from it. Set
  Start to Free." say what keeps an end from being tangent, for the last
  section and End alike. An end at a point says "The last section is a point,
  which has no faces beside it. Set End to Free."
- The loft leaves a tangent end out of the body, also where the next section
  lies to the side or lower down, so it rises off a pillar and arches over. With
  `Subtract` it goes into the body instead.
- A weight can make the sides run back over themselves, between sections of the
  same size from 3 on. The dialog refuses that with the end to lower and a
  weight that builds: "The sides fold back over themselves. Lower the weight of
  Start to 2.9 or less.", or "Lower the weights of Start and End to 2.9 or
  less." where one alone doesn't help. Without a lighter weight that helps it
  says "Change the weights, or use sections that are more alike." instead. Sides
  that come back beside themselves are fine, as at the rim of the crater a heavy
  start makes around a smaller last section.
- A loft that crosses itself elsewhere, as an arch down to a section far below
  its start does, says "The loft crosses itself. Change its weights, or use
  sections that are more alike."
- Setting an end to `Free` drops its weight. It starts at 1 again when set back
  to `Tangent`, also where the weight was typed with a parameter.

### What is stored

`Loft` gains `centerline: CurveChain`, empty for none, changed by
`LoftChange::SetCenterline`. Like the sweep's fields it reads as empty when
missing and is left out of the saved step while empty.

A move in the list writes the same `LoftChange::SetSections` as a pick, so it
saves nothing new. `points` names its sketches and has no order of its own.

It also gains `points: Vec<LoftPoint>`, a sketch and the id of its Point for
each of `sections` that is a point, changed by `LoftChange::SetPoints` and
left out while empty. A loft keeps the Point it was made with: more points or
a region drawn into that sketch later leave the loft alone, and a deleted
Point says "The sketch point of a section was deleted. Pick the sections
again."

And it gains `closed: bool`, changed by `LoftChange::SetClosed`, which reads
as false when missing and is left out while false.

And `follows_turns: bool`, which every new Loft has set and a loft saved
before it reads as false. The dialog doesn't show it, and changing a saved
loft leaves it as it was, so no saved loft changes its shape
(`saved-format.md` section 11).

And `makes_planes: bool`, handled the same way: every new Loft has it set, one
saved before it reads as false and keeps the splines its flat sides were made
of.

`start` and `end` are `LoftEnd::Free` or `LoftEnd::Tangent { weight }`,
changed by `LoftChange::SetStart` and `LoftChange::SetEnd`, read as free when
missing and left out while free. A tangent end holds no reference to a face, it
looks for the faces along the section in the model before the step.

### How it builds

The kernel matches the corners of the sections by where they lie. Where two
sections face about 88 degrees or more apart it may join the inside of one to
the outside of the other, depending on the corner each outline starts at, and
the loft turns inside out. So a loft with `follows_turns` whose sections face
80 degrees or more apart, any two of them, is matched as a straight stack:
each section is turned back like a frame carried from one to the next, matched
there and put back, and the kernel lofts through the matched outlines with its
own check off. Below 80 degrees the kernel matches the sections itself and
shape and names are the same with and without the flag. A loft with a
centerline or with `Closed` doesn't need the flag and ignores it.

Sections face the way that leads through them, so two on parallel planes face
180 degrees apart where the way goes up to one and down to the other:

- A section on the plane of the one beside it faces against it, as after a
  bend over to it, however its outline was drawn.
- A section over or under the one before folds straight back, as in a bowl with
  a thick wall. It faces like that one and its corners join the ones they lie
  over, as in the kernel. It counts as over the other when their middles lie
  closer, seen along their planes' normals, than the wider of the two reaches.

A point goes to the kernel as a vertex (`ThruSections::AddVertex`, or a
vertex among the sections of the pipe shell). A loft with a point and two or
more regions is built once more without the point, to name its sides as there
(`naming.md` section 17).

The kernel counts a point as a section of one edge. It would then join the
regions by angle about their middle and cut their edges, so with two or more
regions `Loft::build` in occara matches the regions alone
(`BRepFill_CompatibleWires`) and hands the kernel the matched outlines with
its own check off. The pipe shell matches its sections again whatever it is
given, so a centerline takes one region only until the kernel leaves points
out of the count. The pipe also sweeps the whole centerline, past a point into
a second cone. So how far the centerline runs on past the point is measured
first, along it from the place nearest to the point. Within the millionth of a
millimeter the kernel gets the point level with the end of the centerline, since
from 1e-7 mm on its solid is broken or sound by how it rounds.

The kernel's own closed loft (`ThruSections` with the first section added
again at the end) meets itself at an angle, 60 degrees for three circles
around a ring and 28 for four. So `ClosedLoft` in occara builds the sides
itself: per edge of the matched sections one surface, whose poles follow
the closed cubic curve through the poles of the sections, which bends evenly
at every section. The kernel then sews the sides into a solid. It matches the
sections by where they lie, which joins the inside of one to the outside of
the next when a ring turns by more than a right angle between them, so the
sections are always matched as the straight stack of an open loft that turns
far. That also holds for two sections that follow each other
on one plane. Around a ring that leaves its plane the frame comes back turned,
and every section takes its share of that turn, so no part of the ring twists
more than the others.

The sides are named after the fragments of the first section, as in the same
loft without `Closed` where all sections have as many corners.

The kernel has no loft that goes on from a face with a weight. So a loft with a
tangent end is built like the closed one, by `TangentLoft` in occara: per edge
of the matched sections one surface along the open cubic curve through the
sections, whose slope at a tangent end comes from the face beside it.

- Every slope rises off the section alike, and where two edges meet at a corner
  it lies in the faces of both, along the edge they share. In between it leans
  evenly from one corner to the next. So neighboring sides meet without a gap
  and each is tangent to its face all along.
- The slopes are the weight times the distance between the two sections long on
  average, longer on the outside of a bend than on its inside in proportion to
  how far each side has to go. An arch between two faces that look the same way
  so keeps its width, at a weight of 2 about that of a half circle.
- A free end runs out straight, without curving at the section. A loft with
  both ends free is the kernel's.
- The body decides which way the loft leaves a tangent end. Just inside the
  edges of the section it looks on which side the solids lie. An edge that sees
  them on both sides has no say, and where the others agree the loft goes to the
  other side, or into the solids with `Subtract`. Where no solid lies there, as
  at the rim of a hole, the loft goes away from the faces that end at the
  section. The way to the next section decides only when that leaves it open: the
  solids or the faces lie on both sides, or the faces run through. So no change of
  a length turns the loft around. The corners of the sections are matched
  along these directions, with or without `follows_turns`.
- Neighboring sides and the faces at the ends share their edges from the start.
  Sewing them loses edges where a side comes back near itself.
- The kernel's check for shapes that cross themselves misses sides that lie on
  themselves. So each side is first followed along nine lines from the first
  section to the last. It folds where its normal turns over at one place, or
  where it stands still. A bend counts as such a place when it turns over within
  a millionth of a millimeter, which refuses walls a few micrometers thick
  between sections that are almost the same size. The weight
  the dialog names is the first one from below that folds, less a little, and the
  loft is built with it before it is named.
- Then it is checked for crossing itself, as a closed loft is. Its faces have the
  names of the same loft with free ends.

The kernel makes every side a spline surface, also one that is flat. A fillet
between two of those is a spline too, and a Shell over it can run without end.
So with `makes_planes`, `FlatSides` in occara puts the flat sides on planes as
the last thing the Loft step does to its own solid, whichever way it was built,
closed, tangent and along a centerline too. Later steps then see a flat face: a
fillet between two of them is a cylinder, and a sketch can lie on one.

- A side is flat when no pole of its surface lies more than 1e-7 mm, the
  kernel's own tolerance, off the plane through the poles furthest apart.
  Sides that are meant to be flat lie within 1e-14 mm of it and the next ones
  more than 1e-3 mm off, so nothing comes near the limit. Every other side stays
  the surface it was.
- A flat side that folds back over itself, as where a section lies lower than the
  one before it, keeps its spline too. On a plane its outline would run back
  on itself, which the kernel lets pass as valid.
- The edge between two flat faces becomes a line when it is straight, between
  the same corners. All other edges are kept, a bent one between a flat side and
  its section too. A flat side and the side beside it share the edge they
  shared before, so nothing is sewn and no gap can open.
- A flat ring, as between two circles on one plane, loses its seam, and a flat
  side that ends at a point loses its edge without length there, since a plane
  has neither. All other faces, edges and corners keep their names.
- With `Add`, a flat side level with a side of the body becomes one face with
  it, as an extrude's does, and so do flat sides of the loft itself that lie on
  one plane.
- When the kernel finds the solid with planes invalid, the step keeps the one
  with splines.

With a centerline the loft builds with `BRepOffsetAPI_MakePipeShell` along
it, one section per sketch in loft order, instead of
`BRepOffsetAPI_ThruSections`. Caps keep the names of a loft without a
centerline. Each fragment of the first section's outline makes one side
face per centerline curve, named after that fragment and told apart by the
curve's place along the centerline, so a centerline of several curves names
every side face.

## Left for later

- Loft rails (guide curves the loft's sides run along, Fusion's Rails guide
  type). OCCT's `ThruSections` takes no guide curves and the pipe shell
  takes one auxiliary spine, which orients but does not shape the sides, so
  rails need a new kernel routine (a Gordon surface or a filled skin through
  the sections and rails).
- A rounded end at a loft's point (Fusion's Point Tangent). The loft always
  runs into the point as Fusion's Sharp does.
- An end that also matches how the faces beside it curve (Fusion's Smooth, G2),
  an end at a right angle to its section or at a typed one (Fusion's Direction),
  and picking the faces an end goes on from.
- A corner of a body or the origin as a loft's point.
- Taking a section out in the list, turning the whole order around and sorting
  the sections by where they lie.
- Twist, taper and a guide rail along a path with corners (sweep-path.md).
- Twist and taper on a closed path. A twist there must turn the profile onto
  itself where the path closes (a whole turn, or half a turn for a
  rectangle) and a taper must end at the size it started, so both need their
  own rules.
- Profile scaling Stretch for a guide rail sweep (OCCT's pipe shell scales
  uniformly only).
- A smooth close around a closed centerline. The kernel closes the ring
  without making its two ends meet smoothly, so sections of different sizes
  leave a kink at the first section, 5 to 10 degrees in the rings measured.
