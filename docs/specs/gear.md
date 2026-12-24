# Gear

Status: built after 0.1.

Scope: the Gear step of a Part. A straight gear with teeth outside is one
dialog: pick a center, type the number of teeth, accept. Two gears with the
same Module run together, and the dialog says how far apart to put them.
Racks, gears with teeth inside, slanted teeth and an assembly command that
turns two gears into each other are left out here ("Later").

Builds on: the step dialogs (`steps.md`), value boxes and drag handles
(`ux-core.md` section 2.4), what a click picks (`picking.md`), face and
edge names (`naming.md`) and saved files (`saved-format.md`).

## What the user does

1. Gear sits in the Create group after Coil, before Hole, in the toolbar
   and the tool gallery, and the tool search finds it by its name and by
   "cog", "cogwheel", "spur", "pinion" and "involute". It is never greyed:
   on an empty part it makes the first body. It has no key.
2. The dialog shows, top to bottom:
   - Center, a pick field.
   - Teeth, a whole number from 8 to 200.
   - Module (mm), the size of the teeth, from 0.5 to 20.
   - Width (mm), how far the gear is extruded.
   - Play (mm), between this gear and a second one, from 0 up.
   - Turn (degrees), which turns the teeth about the center.
   - Outside (mm), read only: the width across the tips, Module times
     Teeth plus 2.
   - Operation, segment buttons Add and New body. There is no Subtract,
     since a hole in the shape of a gear is no gear with teeth inside: the
     tips of a gear in it would touch its bottoms.
   - Teeth of a second gear, a calculator that is not part of the step,
     with one line under it: "Put its center 40 mm from this one along the
     part's X and set its Turn to 9 deg."
3. A new Gear has 20 teeth, Module 2 mm, Width 10 mm, Play 0.4 mm, Turn 0
   and Add. It opens on the origin with no field picking, so an empty part
   shows a gear 44 mm across at once.
4. Center takes a flat face, a round edge or a sketch point, and starts as
   the part's origin. One pick fills it and ends picking. Its x, shown
   for every center but the origin, puts the gear back there and picks
   nothing. While it picks, the preview is off, so the
   body under the gear can be picked, and every point of the shown
   sketches shows. A sketch point under the cursor wins over an edge, and
   a round edge over a face.
   - Flat face: the gear sits on the face's center and grows out of it.
     The center is the middle of its area without the holes, the point
     Joint offers for it.
   - Round edge, a whole circle or an arc: the gear sits on its center and
     grows out of the flat face the edge bounds. An edge between curved
     faces has none, and the gear grows toward the part's upper side.
   - Sketch point, also the center of a circle: the gear grows along the
     sketch's normal. The sketch stays shown, so its other points take a
     second gear and its circles the bore.
5. A flat face, a round edge or a sketch circle selected before Gear opens
   fills Center (`picking.md`, The selection seeds the tool).
6. Width has an arrow in the view, like Extrude's Depth.
7. Teeth, Module, Width, Play and Turn take parameters and expressions.
8. The bore is a Hole on the gear's face or on the same sketch point.

## Two gears that run together

1. Both need the same Module. Their axes then sit Module times the sum of
   both numbers of teeth, divided by 2, apart. The calculator works that
   distance out, and it never depends on Play.
2. Play is the way one gear can be turned while the other is held still,
   measured along the circle of Module times Teeth across. Half of it
   comes off this gear's teeth and half off the other's, so both gears of
   a pair take the same Play. A gear with another Play still runs: the
   pair then has the mean of both.
3. For Turn the calculator reckons with a second gear whose center lies
   along the X direction of this one, and gives the smallest Turn from 0
   up that puts the first gear's teeth in the middle of the second's gaps.
   At no Turn the first tooth points along that X. The line names it by
   the Center: "the part's X" on the origin, "the sketch's X" on a sketch
   point, "the X of a sketch on this face" on a flat face and "the X of a
   sketch in the plane of this edge" on a round edge. A face and the points
   of a sketch on it have the same X, so either can hold either gear.
4. The number typed there starts at 20, takes what Teeth takes, and stays
   while the tab is open. Enter in it leaves the dialog open, and Esc puts
   back what it held before the typing. It is never saved and no undo step.
   A refused one shows its hint above the footer and doesn't block Accept.

## The tooth

The shape is fixed for good, since saved gears must build the same in
every later version ("What is stored").

- The sides are involutes of a 20 degree pressure angle, the standard
  shape for gears, so any two gears of one Module run together. The angle
  is not a choice in the dialog.
- The tips reach one Module past the pitch circle, the roots 1.25 Modules
  inside it, which leaves a quarter of a Module of air at each tip.
- The root is the curve a cutting rack leaves whose tips are rounded by
  0.38 Module. It is round where teeth break and never touches the other
  gear.
- At 17 teeth and fewer that rack cuts into the foot of the tooth. The neck gets
  thinner, and the axis distance stays the simple rule above. Shifted
  teeth, the other cure, would change that distance.
- Play takes the same width off both sides of each tooth.

Each tooth is four faces: its two sides, its tip (part of a cylinder) and
the root before it. A side is a smooth curve of 4 cubic pieces and at
most 0.00002 mm off at Module 2, a root one of 9 and at most 0.0012 mm
off.

## What the user sees, in errors and notes

- "The face at the center is no longer in the model. Pick another
  center.", "The edge at the center is no longer in the model. Pick
  another center.", "The sketch point at the center is gone. Pick another
  center." and "The sketch of this gear was deleted. Pick another
  center.", each with Pick again on Center.
- "The face at the center is not flat. Pick a flat face, a round edge or a
  sketch point." and "The edge at the center is not round. Pick a round
  edge, a flat face or a sketch point.", when a step before it changed the
  face or the edge.
- "The play leaves the teeth no tip. Enter less play or a larger module."
  when the tip would be narrower than a tenth of a Module.
- "The gear could not be built. Try other sizes." when the kernel fails.
- Info lines, which block nothing:
  - "Below 12 teeth a gear runs less evenly."
  - "The teeth are 0.62 mm wide at the tip. A 0.4 mm nozzle needs 0.8 mm
    for two lines." below 0.8 mm.
  - "Doesn't touch the body, so this becomes a separate part." like
    Extrude's.
- A number field refusing its text shows its hint: "Teeth: Enter a whole
  number from 8 to 200, like 20.", "Module: Enter a length from 0.5 to 20,
  like 2 mm.", "Play: Enter a length from 0 up, like 0.4 or 0.2 mm.".
- The errors of joining it with the body are Extrude's.

## What is stored

A new step kind, so nothing saved before changes. It raises the modeling
module to version 31 (`saved-format.md` section 2).

```rust
ModelingOperation::Gear(Gear)
ModelingChange::Gear(GearChange)     // one variant per field

pub struct Gear {
    pub center: GearCenter,
    pub teeth: u32,
    pub module: f64,     // mm
    pub width: f64,      // mm
    pub play: f64,       // mm
    pub turn: f64,       // radians
    pub new_body: bool,
}

pub enum GearCenter {
    Origin,
    Face(TopoRef),
    Edge(TopoRef),
    Point { sketch: Uuid, point: Uuid },
}
```

The outline is worked out from these numbers on every build with the
shared math functions and a fixed number of steps
(`crates/modeling-module/src/gear_tooth.rs`), so it has the same bits on
every platform (`saved-format.md` section 11). A better tooth later is a
new field whose default is this one. `crates/replay-check/tests/gear.rs`
holds the bits of 40 gears and of the X on faces, and turns pairs of every
number of teeth through a whole pitch.

Every face is named by its tooth and its side, or as the gear's bottom or
top. Teeth count from the one Turn points at, against the clock, so a
picked face keeps its name when any number of the gear changes. A tooth
that is gone after Teeth got smaller is reported like any other lost
face.

## Why these start values

| Value | Reason |
| --- | --- |
| Module 2 mm | At 2 every gear from 8 teeth up ends in tips at least 0.8 mm wide, two lines of a 0.4 mm nozzle. At 1.5 that takes about 20 teeth |
| Play 0.4 mm | Guides for printed gears name 0.2 to 0.4 mm for a pair, and printed teeth come out 0.1 to 0.2 mm too thick. Too loose rattles, too tight jams |
| Width 10 mm | A quick first print. Gears under load want more |

## Later

- A rack and a gear with teeth inside, as a Type of this step.
- In an assembly, a motion link that reads the teeth of both gears, and a
  command that turns the second gear into the first.
- Slanted teeth. Shifted teeth for small gears, as a number that starts at 0.
