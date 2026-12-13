# Coil

Status: built after 0.1.

Scope: the Coil step of a Part, Fusion's Coil for a first release. A coil
sweeps a small section along a helix around an axis, so a spring, a
helical groove cut into a shaft or a helical rib on a body is one dialog,
without drawing a path. A circle or a square section, a diameter,
revolutions with a pitch or a height, and the modes Add, Subtract and New
body.

Builds on: the Axis field (`picking.md`, Axis fields), value boxes and drag
handles (`ux-core.md` section 2.4), the step dialogs (`steps.md`), face and
edge names (`naming.md`).

## What the user does

1. Coil sits in the Create group after Loft, before Hole, in the toolbar
   and the tool gallery, and the tool search finds it by its name and by
   "spring", "helix" and "spiral". It is never greyed: on an empty part it
   makes the first body. It has no key.
2. The dialog shows, top to bottom:
   - Axis, with the origin axes as X, Y and Z buttons and Flip under it,
     like Revolve's Axis.
   - Diameter (mm).
   - Size by, segment buttons Pitch and Height.
   - Revolutions (turns).
   - Pitch (mm).
   - Height (mm).
   - Section, segment buttons Circle and Square.
   - Section size (mm).
   - Operation, segment buttons Add, Subtract and New body, like
     Revolve's Operation.
3. Axis takes what Revolve's Axis takes: a sketch line, a straight or
   circular edge, a face (a flat face's normal through its center, a
   cylinder's or cone's axis), a datum plane's normal or an origin axis.
   One pick fills the field and ends picking. Flip runs the axis the other
   way, so the coil grows from its start the other way, and about a
   straight edge or a curved face starts at its other end. While the dialog
   is open the axis draws as a dashed line with an arrow, like Revolve's.
4. A new Coil opens with Axis empty and picking, like a new Revolve, and
   builds nothing until it has an axis. Accept waits with "Pick the axis
   for the coil.".
5. The selection seeds the Axis like every tool (`picking.md`, The
   selection seeds the tool): a circular edge, a cylindrical face, a
   straight edge, a sketch line or a flat face selected before Coil opens
   fills the Axis, and the dialog then opens with no field picking. Coil
   on the suggestion bar is left out of this release.
6. A circle or a cylinder taken into Axis, by the selection or by a pick
   in the dialog, sets Diameter to its diameter, Section size to a tenth
   of it and Pitch to a quarter of it, so the coil wraps that circle or
   shaft at once. This holds for a new Coil until a number of the dialog
   is typed, after which picks leave the numbers alone. Editing a Coil
   keeps its numbers whatever the Axis takes.
7. A new Coil starts with Diameter 20 mm, Size by Pitch, Revolutions 5
   turns, Pitch 5 mm, Section Circle, Section size 2 mm and Add: a spring 25 mm
   high of 2 mm wire.
8. Size by says which two of Revolutions, Pitch and Height the user gives:
   - Pitch: Revolutions and Pitch are typed, Height reads Revolutions
     times Pitch.
   - Height: Revolutions and Height are typed, Pitch reads Height divided
     by Revolutions.
   The row that is not typed stays in place, greyed, reading its value
   ("= 25 mm"), and follows the other two, so pressing Size by moves no
   row and a first-time user sees all three. Switching Size by keeps the
   coil as it is: the newly typed row starts at the value it read.
9. Revolutions takes any number above 0 and up to 100, fractions too
   (2.5 turns end the coil on the other side of the axis). Pitch, Height,
   Diameter and Section size take lengths above 0.
10. Diameter is measured to the center of the section, the mean diameter
    of a spring. The coil's outer diameter is Diameter plus Section size,
    its inner diameter Diameter minus Section size.
11. Height runs along the axis from the center of the first section to
    the center of the last, so the coil's overall length is Height plus
    Section size. Pitch is the distance along the axis between one turn
    and the next.
12. Section size is the circle's diameter, or the square's side. The
    section lies in a plane through the axis and keeps its place in it all
    the way round: the square keeps two sides parallel to the axis and two
    across it, so the coil never twists.
13. Where the coil starts: the first section sits on the line through the
    axis's start across the axis, at Diameter / 2 from the axis. The
    axis's start is:
    - the center of a circular edge,
    - the end of a cylindrical or conical face the axis runs away from,
      so the coil wraps the face from that end,
    - the end of a straight edge the axis runs away from, so a coil about
      an edge of a box rises along the edge into the box whichever way
      the box was extruded or turned, and Flip starts it at the other end,
    - the first point of a sketch line, from which the coil runs toward
      its second point, or away from it with Flip,
    - the center of a flat face,
    - a datum plane's origin, from which the coil runs along the plane's
      normal,
    - the origin for an origin axis, from which the coil runs along that
      axis.
    Before Flip, the axis of a circular or straight edge and of a
    cylindrical or conical face points toward +Z, or toward +Y when it lies
    across Z, or toward +X when it runs along X, so a coil about a shaft's
    bottom rim rises into the shaft and one about its top rim rises away
    from it.
    The first section sits toward the world X axis laid across the coil's
    axis, or toward world Y when the axis's direction has an X part above
    0.9 (the axis runs within 25.84 degrees of X), as a joint's frame lays
    the part's X axis across its axis (`joint-alignment.md`). So a coil
    about Z or Y starts on the +X side, and a coil about X on the +Y side.
    An axis turned across 25.84 degrees from X moves the start a quarter
    or half turn about the axis. This rule decides where every saved coil
    lies, so it stays: a later Start angle number turns the start about
    the axis from here and stores 0 for coils saved before it.
14. The coil winds right handed about the axis as Flip points it, like
    most springs and screw threads: seen from its end, looking back along
    the axis, it turns counterclockwise as it rises.
15. Operation: Add fuses the coil into the bodies it touches, Subtract cuts
    it out of the bodies, New body adds it as a body of its own. A new
    Coil starts with Add, which on an empty part or away from every body
    makes a body of its own, like Extrude's Add.
16. The first number takes typing, Diameter. Tab moves typing to the next
    typed number like other steps. Diameter has a drag handle: an arrow
    at the first section's center, pointing away from the axis.
    Pitch has an arrow along the axis from the first section's center,
    Height an arrow along the axis from the first section's center to the
    last's height, and Section size an arrow across the axis from the
    first section's center. Each shows while its number takes typing,
    with its value box, like a Hole's. Revolutions is typed only.
17. The preview draws what the coil adds green and what it removes red,
    translucent, like an Extrude, and the Parts panel lists the part a New
    body coil makes.
18. Errors and warnings show in the status block above the footer. An
    axis error offers Pick again on Axis. Esc, Accept, Cancel, undo inside
    the dialog, Undo right after Cancel and the recovery file work as for
    every step dialog (`steps.md`): Accept makes the whole draft one undo
    step, and the tip of Undo then reads "Undo Coil 1".
19. On Compact and Phone the dialog opens as a bottom sheet, and as a side
    sheet with a phone held sideways, like every step dialog
    (`ux-core.md` section 5). The segment buttons of a row stay on one
    line at a phone's 390 px width.

## What the user sees, in errors and warnings

- "Pick the axis for the coil." under the dialog while Axis is empty.
- The axis errors of Revolve when the picked axis is gone or gives no
  line, prefixed with the field: "Axis: The axis edge is no longer in the
  model. Pick another axis." and its siblings for a datum, a sketch line,
  a face, a curved edge or a face without an axis, each with Pick again on
  Axis.
- "The section reaches the axis. Enter a diameter larger than the section
  size." when Diameter is not larger than Section size, so the inner side
  of the coil would cross the axis.
- "The turns touch or overlap. Enter a pitch larger than the section
  size." when Pitch (typed, or Height divided by Revolutions) is not
  larger than Section size, so one turn would run into the next. With Size
  by Height it reads "Enter a larger height, fewer revolutions or a
  smaller section." instead of the second sentence.
- A number field refusing its text shows its hint like other steps:
  "Revolutions: Enter a number of turns above 0 and up to 100, like 5 or
  2.5." and "Pitch: Enter a length above 0, like 2 or 0.5 mm." and the same
  for Height, Diameter and Section size.
- "Subtract needs a body to cut from. Pick Add or New body." when Subtract
  has no body, like Extrude's.
- "This cut would remove the whole body. Make it smaller, or delete the
  body instead." like Extrude's.
- "This cut removes nothing." as a warning when a Subtract coil misses
  every body, "This adds nothing." when an Add coil lies inside the body,
  and "This doesn't touch the body, so it makes a separate part." when an
  Add coil touches no body, like Extrude's.
- "The coil could not be combined with the body. Try a slightly different
  size or position." when the boolean fails, like Extrude's, and also when
  it gives no body the step can vouch for ("How it builds"). A circle
  section spring that touches a rod exactly, its Diameter the rod's
  diameter plus Section size, meets the rod only along a line and gives
  this message: a Diameter 0.1 mm larger or smaller builds. A circle coil
  where one turn meets the next on a flat face of the body, like a coil in
  a bore a whole number of pitches long that runs past the bore's end,
  gives it too: a slightly different Pitch, Height or Revolutions builds.
  So do a second coil crossing a groove of the same diameter and a coil
  reaching two bodies that overlap each other.
- "The coil could not be built. Try other sizes." when the kernel fails to
  sweep the helix.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`
section 11): projects saved before it load and build as they did.

```rust
ModelingOperation::Coil(Coil)        // appended after Combine
ModelingChange::Coil(CoilChange)     // appended after Combine

pub struct Coil {
    pub axis: Option<Axis>,      // as Revolve's, None until picked
    pub diameter: f64,           // mm, to the center of the section
    pub revolutions: f64,        // above 0, fractions allowed
    pub size: CoilSize,          // which two numbers the user gives
    pub section: CoilSection,
    pub section_size: f64,       // mm, the circle's diameter or the square's side
    pub mode: ExtrudeMode,       // Add, Subtract or NewBody
}

pub enum CoilSize {
    Pitch { pitch: f64 },        // Height reads revolutions * pitch
    Height { height: f64 },      // Pitch reads height / revolutions
}

pub enum CoilSection { Circle, Square }

pub enum CoilChange {
    SetAxis(Option<Axis>),
    SetDiameter(f64),
    SetRevolutions(f64),
    SetSize(CoilSize),
    SetSection(CoilSection),
    SetSectionSize(f64),
    SetMode(ExtrudeMode),
}
```

`CoilSize` stores the two numbers the user typed, as Fusion stores its
coil type and its two values, so a coil keeps what was typed (and the
expressions bound to it) whichever pair it was given in, and an edit of
one number never moves the other typed number.

The numbers are `Number::Revolutions`, `Pitch`, `Height` and
`SectionSize`, appended to `Number`, beside `Diameter`, and take
parameters and expressions like the others. Only the numbers the user
types are inputs: with Size by Pitch, Height is not an input and holds no
expression, and the other way round. Switching Size by drops the
expression of the number that stops being typed, like switching a Hole's
type drops the expressions of numbers it no longer has. Revolutions shows
the new unit `turns` (`Unit::Turns`, two decimals, never stored).

### Face names

Every face the coil makes is named by the step and what it is, so a
Fillet, a Sketch, a joint or a later step that picked it keeps it when the
coil's numbers, its axis or its mode change:

```rust
NameTag::CoilSide { side: u8, turn: u32 } // the face swept from section side `side` in turn `turn`
NameTag::CoilCap { side: CapSide } // the flat end at the first (Start) or last (End) section
```

Each section side sweeps one face per turn the coil starts, so 2.5
revolutions give three faces per side, `turn` 0 at the first section. The
circle's one side is `side` 0. The square's sides are numbered 0 for
the side facing away from the axis, 1 for the one facing the axis's start,
2 for the one facing the axis, 3 for the one facing the axis's end. A
coil's edges are named after the faces they lie between (`naming.md`
section 2), as a sweep's are, so a Fillet on a square coil's helical edge
keeps it when Pitch, Diameter or Revolutions change. Faces the coil makes
where it meets a body under Add or Subtract keep these names through the
boolean, and the edges where they meet the body are named after both
faces, as an Extrude's are.

## How it builds

- The helix runs on a cylinder of radius Diameter / 2 about the axis, as a
  line on the cylinder's unrolled surface, which the kernel approximates
  as a 3D curve (`GeomLib::BuildCurve3d`), one edge per turn joined at
  exact helix points. One edge for many turns came out less accurate and
  slower to show.
- The section is built in the plane through the axis and the first
  section's center, and swept along the helix with a fixed binormal along
  the axis (`BRepOffsetAPI_MakePipeShell::SetMode` with a direction), which
  keeps the angle between the section and the axis constant. A plain pipe
  along a helix (Frenet or corrected Frenet) twists the section, so the
  coil never uses one.
- The sweep's surfaces are held to degree 9, below the kernel's default
  of 11, so a circle section of 2 mm on a diameter of 20 mm meshes into
  about 18,000 triangles per turn at the view's deflection where it made
  26,000. A torus of the same size takes 6,400.
- A circle section's edge starts and ends on its side away from the
  axis. A shaft of the coil's diameter cuts the section through its
  points along the axis, and a seam there, or on the end face of the
  shaft the coil starts at, made the boolean miss or break the body.
- The sweep is closed into a solid with its two flat end caps and
  combined with the body by its mode. The step gives only a body it can
  vouch for and otherwise fails with "The coil could not be combined with
  the body.", never a wrong body, a body the kernel's checks refuse or a
  false "This adds nothing." or "This cut removes nothing.". It vouches for
  the body it hands on (its faces merged, unless merging breaks it) when
  the kernel's checks pass, the volume added or removed agrees within 0.5%
  of the coil with what a boolean of its own finds the coil shares with
  the body (the coil less that for Add, that for Subtract), and within 4%
  of the coil with the share of 384 points spread through the coil that
  lie in the body, and exactly when the coil vanished, stayed whole
  or apart, or the cut removed nothing. It tries the plain booleans first
  and then once more with gaps and overlaps up to 0.0001 mm taken as
  touching.
- Each turn is its own face, so a spring draws a line along its side at
  every place where one turn meets the next, as the app draws every edge
  between faces, like a fillet's tangent edges.

## Decisions (Fusion where the issue left a choice)

1. Size by Pitch or Height, Revolutions always typed, as the issue asks
   ("a pitch or a height, revolutions"). Fusion also offers Height and
   Pitch with the revolutions following, left out: a third variant of
   `CoilSize` can add it.
2. Diameter to the center of the section, as spring makers give a mean
   diameter and Fusion places its section On center by default. Fusion's
   Inside and Outside section positions are left out.
3. Section size is the circle's diameter or the square's side, one number
   named like Fusion's.
4. Right handed only. A left handed coil is a new field with a default
   (`left_handed: bool`).
5. The axis's start places the coil, rather than a plane and a center
   point like Fusion, as the issue asks for Revolve's Axis field. A
   cylindrical face starts the coil at its end, so a helical groove along
   a shaft takes one pick.
6. Revolutions from above 0 to 100, which holds springs and long augers.
   The build time of a coil grows with its revolutions.
7. The untyped number of Revolutions, Pitch and Height shows greyed with
   its value, so the three rows stay in place, rather than Fusion's two
   rows that change with the type.
8. Face names by section side and turn, counted from the first section,
   so changing the pitch, height, diameter or axis keeps every name, and
   changing the revolutions keeps the names of the turns that remain.

## Left out

- The Triangle section: a triangle points either toward the axis or away
  from it (Fusion offers both), a choice for a later release, which adds
  `CoilSection` variants.
- Left handed coils, taper (a conical coil), flat spirals, ground or
  closed spring ends and Fusion's section positions.
- Modeled threads: whether they come from Hole or from Coil stays open.
- A plain Helix curve to sweep along: Sweep takes flat sketch paths only.
- Coil on the suggestion bar.
