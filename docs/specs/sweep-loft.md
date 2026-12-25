# Sweep and loft options

Scope: the options Fusion's Sweep and Loft have beyond a plain sweep and
loft: a round profile without a sketch, twist, taper and orientation of a
sweep, a sweep along a path with a guide rail, and a loft along a
centerline. What the user does and sees,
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
3. With `Path + guide rail`: a Guide rail field. It picks sketch curves like
   Path does and follows the same `Chain selection` checkbox: checked, a
   click picks a tangent chain, unchecked, single curves. The walk joins the
   rail's curves end to end like the path's. The rail may lie in the path's
   sketch or in another one.
4. With `Path`: Orientation, `Perpendicular` (the profile turns with the
   path, as every sweep did so far) or `Parallel` (the profile keeps the
   orientation it was drawn in and only moves along the path, like
   Fusion's Parallel).
5. With `Path`: Taper angle and, while Perpendicular, Twist angle, both
   numbers in degrees with labels and units, typed like any step number
   (expressions and parameters included). The first of them takes typing as
   soon as the dialog opens.
6. With `Path + guide rail`: Profile scaling, `None` (the rail only turns
   the profile about the path) or `Scale` (the profile also grows or shrinks
   so it keeps touching the rail).
7. Operation, as before.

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
  Twist or Taper: the dialog says "Twist and taper need a path with two
  ends. Pick an open path, or set both to 0." with Pick again on the Path
  field. Orientation and a guide rail work on closed paths.
- A sweep with all options at their defaults (Path, Perpendicular, no
  twist, no taper) builds exactly as before, with the same face names.

### Round profile

`Round` sweeps a rod or a tube along the path without a sketch or a plane
for its section, like Fusion's Pipe. The dialog then reads:

1. Diameter, a tenth of the body's shortest side for a new one, or 10 mm
   without a body.
2. `Hollow`, a checkbox. Checked, the rod is a tube and Thickness below it
   sets its wall, inward from the diameter. It starts at 1 mm, or at a
   quarter of the diameter when that is less.
3. Path and `Chain selection` (sweep-path.md), and Operation.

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
  not depend on their sketches.

Two new step numbers, `Number::Twist` and `Number::Taper`, carry the typed
expressions like other step numbers. `SweepChange` gains `SetOrientation`,
`SetTwist`, `SetTaper`, `SetGuide` and `SetRound`. A round profile's sizes
are `Number::Diameter` and `Number::Thickness`.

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
- Twist and taper on a closed path. A twist there must turn the profile onto
  itself where the path closes (a whole turn, or half a turn for a
  rectangle) and a taper must end at the size it started, so both need their
  own rules.
- Profile scaling Stretch for a guide rail sweep (OCCT's pipe shell scales
  uniformly only).
- Fusion's Distance (sweep along part of the path).
- A smooth close around a closed centerline. The kernel closes the ring
  without making its two ends meet smoothly, so sections of different sizes
  leave a kink at the first section, 5 to 10 degrees in the rings measured.
- Loft end conditions (tangency or curvature to an adjacent face) and a
  closed loft.
