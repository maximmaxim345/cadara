# Sweep and loft options

Scope: the options Fusion's Sweep and Loft have beyond a plain sweep and
loft: a round profile without a sketch, twist, taper and orientation of a
sweep, a sweep along part of its path or along a path with a guide rail,
and a loft along a centerline. What the user does and sees,
what is stored, and what is left for later.

Builds on: the Sweep and Loft steps, the Sweep path and its `Chain
selection` checkbox (sweep-path.md), step numbers with expressions and the
draft preview in green and red.

## Sweep

### What the user does and sees

The Sweep dialog starts with Profile, `Sketch` or `Round` (segment buttons,
`Sketch` for a new sweep). With `Sketch` it then reads, top to bottom, like
Fusion's:

1. Type: `Path` or `Path + guide rail` (segment buttons, `Path` for a new
   sweep).
2. Profiles, Path and `Chain selection`, as before.
3. Extent: `Whole path`, `Distance` or `Share`, with the number below it and
   `Flip` beside the number (Extent below).
4. With `Path + guide rail`: a Guide rail field. It picks sketch curves like
   Path does and follows the same `Chain selection` checkbox: checked, a
   click picks a tangent chain, unchecked, single curves. The walk joins the
   rail's curves end to end like the path's. The rail may lie in the path's
   sketch or in another one.
5. With `Path`: Orientation, `Perpendicular` (the profile turns with the
   path, as every sweep did so far) or `Parallel` (the profile keeps the
   orientation it was drawn in and only moves along the path, like
   Fusion's Parallel).
6. With `Path`: Taper angle and, while Perpendicular, Twist angle, both
   numbers in degrees with labels and units, typed like any step number
   (expressions and parameters included). The first number of the dialog
   takes typing as soon as it opens.
7. With `Path + guide rail`: Profile scaling, `None` (the rail only turns
   the profile about the path) or `Scale` (the profile also grows or shrinks
   so it keeps touching the rail).
8. Operation, as before.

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

- `Distance` takes a length along the path in the document's unit, `Share`
  a percentage of the path's length, above 0 and up to 100. Both are step
  numbers with expressions. A distance stays as typed when the path gets
  longer, a share grows with it.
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
  `Share` at 50 %. Switching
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
  A share above 100 warns "The path ends after 100 %, so the sweep does
  too. Enter a smaller share, or sweep along the whole path."
- An expression that comes to 0 says "The sweep needs a distance above 0.
  Enter a larger one, or sweep along the whole path.", for a share "The
  sweep needs a share above 0 %. Enter a larger one, or sweep along the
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
  bool }` and `CurveChain { sketch: Uuid, curves: Vec<Uuid> }` (the sketch
  and its entities, end to end, empty until picked). `None` is the Path
  type,
- `round: Option<RoundProfile>`, where `RoundProfile { diameter: f64, wall:
  Option<f64> }`. `None` is a profile from a sketch. With it the sweep reads
  neither `profile_sketch` and `regions` nor the three fields above, and does
  not depend on their sketches,
- `part: Option<SweepPart>`, where `SweepPart { length: PartLength, flipped:
  bool, start: Option<PathEnd> }` and `PartLength` is `Distance` in
  millimeters or `Share` in percent. `PathEnd` names the end the part runs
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
the path in each plane across it (OCCT's own contact modes either keep the
width or scale from zero). Side faces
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

- Below Sections, an optional Centerline field: a click on a sketch curve
  picks its tangent chain, like Sweep's Path. Empty, the loft builds as
  before. With a centerline the transitions between the sections follow it
  (Fusion's Centerline guide type) while the sections stay where they are
  drawn. The sections may be picked in either direction along the
  centerline.
- A dialog opening on an existing loft picks into Sections, not into the
  empty Centerline field: an optional field never takes the opening pick.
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

### What is stored

`Loft` gains `centerline: CurveChain`, empty for none, changed by
`LoftChange::SetCenterline`. Like the sweep's fields it reads as empty when
missing and is left out of the saved step while empty.

### How it builds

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
- Loft to a point (a sketch point as the first or last section). OCCT
  supports it (`ThruSections::AddVertex`), but the Sections field picks one
  region per sketch and the stored sections are sketch ids, so it needs a
  point pick in that field and a section type in the saved data. CADara has
  no Point tool outside sketches yet, which Fusion also uses for it.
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
- Loft end conditions (tangency or curvature to an adjacent face) and a
  closed loft.
